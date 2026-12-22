//! Execute a validated plan in order and publish evidence for satisfied prerequisites.
use super::{commands, execution_outcome::ExecutionOutcome, rule_dispatch};
use crate::{
    adapters::provenance::ProvenanceFacts,
    application::{compatibility, external, git_trailers, manual},
    architecture_model::{coverage, model as architecture},
    check_planning::{check_request::CheckOptions, command_applicability},
    config::{CommandCheck, PlannedOperation, RuleSetting},
    domain::{CheckResult, ExecutionStatus, change_selection, constraint, language},
    external_acceptance::provenance_preparation as provenance,
    policy_lifecycle::policy_loading::Loaded,
    quality_ledger::evaluation::{PendingExpiries, RunLedger},
    snapshot::{InputGuard, Materialized, Snapshot},
    test_effectiveness::paired_execution as test_effectiveness,
};
use anyhow::{Context as _, Result};
use serde_json::json;
use std::{
    collections::{BTreeMap, BTreeSet},
    path::Path,
    sync::Arc,
};

pub(crate) struct Schedule<'a> {
    pub options: &'a CheckOptions,
    pub snapshot: &'a Arc<Snapshot>,
    pub loaded: &'a Loaded,
    pub directory: &'a Path,
    pub external: Option<&'a Arc<external::Inputs>>,
    pub git_facts: Option<&'a git_trailers::Input>,
    pub policy_valid: bool,
}

/// Keep the materialization and its guard together through final revalidation.
pub(crate) struct Execution {
    pub checks: Vec<CheckResult>,
    pub facts: rule_dispatch::Context,
    pub proofs: BTreeMap<String, ProvenanceFacts>,
    pub workspace: Option<(Materialized, InputGuard)>,
    pub expiries: PendingExpiries,
}

impl Schedule<'_> {
    pub(crate) async fn run(self, mut facts: rule_dispatch::Context) -> Result<Execution> {
        let plan = &self.loaded.plan;
        let selections = command_applicability::select(
            plan,
            self.snapshot,
            &self.loaded.protected_paths,
            !self.policy_valid,
        )
        .await?;
        let workspace = if self.policy_valid
            && plan.commands.iter().any(|check| {
                selections[&check.id].execute && check.operation() == PlannedOperation::Command
            }) {
            Some(InputGuard::materialize(Arc::clone(self.snapshot)).await?)
        } else {
            None
        };

        let commands: BTreeMap<_, _> = plan
            .commands
            .iter()
            .map(|check| (check.id.as_str(), check))
            .collect();
        let mut ledger = RunLedger::new(plan)?;
        let scope = self
            .snapshot
            .delivery()
            .then(|| self.snapshot.scope_index());
        let mut checks = Vec::with_capacity(plan.order.len());
        let mut proofs = BTreeMap::new();
        let mut satisfied = BTreeSet::new();
        let mut sequence = None;

        for id in &plan.order {
            // Only an immediately adjacent workspace command may reuse this boundary.
            let previous = sequence.take();
            if id == constraint::CHECK_ID {
                // Clauses need final revalidation and bounded diagnostics first.
                continue;
            }
            if let Some(result) = self.inventory_check(id, &facts).await? {
                checks.push(result);
                continue;
            }

            let outcome = if let Some(rule) = plan.rules.get(id) {
                let entry = &self.loaded.catalog.entries[id];
                let exception = ledger.exception(id, entry, rule, self.snapshot).await?;
                let mut result = CheckResult::pending(id, rule.required, rule.severity);
                if exception.outcome(&mut result) {
                    rule_dispatch::validate_sources(&mut result, rule, entry, self.snapshot);
                } else if let Some(reason) = prerequisite_failure(&rule.depends_on, &satisfied) {
                    result.block(ExecutionStatus::Blocked, reason);
                } else {
                    result = self.run_rule(id, rule, &facts, &mut proofs).await?;
                }
                result
                    .metadata
                    .entry("depends_on".into())
                    .or_insert_with(|| json!(rule.depends_on));
                rule_dispatch::finish(&mut result, entry, &self.loaded.evidence, scope.as_ref());
                ledger.apply(&mut result, exception);
                result.into()
            } else {
                let check = commands
                    .get(id.as_str())
                    .context("Missing planned command")?;
                let selection = &selections[id];
                let mut outcome =
                    if let Some(result) = self.stop_before_dispatch(check, selection, &satisfied) {
                        result.into()
                    } else {
                        let (outcome, next) = self
                            .run_command(check, &facts, workspace.as_ref(), previous)
                            .await?;
                        sequence = next;
                        outcome
                    };
                let metadata = &mut outcome.check_result.metadata;
                metadata.insert("depends_on".into(), json!(check.depends_on));
                metadata.insert("change_selection".into(), serde_json::to_value(selection)?);
                metadata.insert("command_definition".into(), serde_json::to_value(check)?);
                outcome
            };
            let (check_result, prerequisite) = outcome.into_result_and_prerequisite();
            if let Some(evidence) = prerequisite {
                satisfied.insert(id.as_str());
                facts.publish(id, evidence);
            }
            checks.push(check_result);
        }
        Ok(Execution {
            checks,
            facts,
            proofs,
            workspace,
            expiries: ledger.pending,
        })
    }

    async fn inventory_check(
        &self,
        id: &str,
        facts: &rule_dispatch::Context,
    ) -> Result<Option<CheckResult>> {
        let plan = &self.loaded.plan;
        if id == language::ALLOW_LIST_CHECK && !plan.languages.is_empty() {
            let snapshot = Arc::clone(self.snapshot);
            let languages = plan.languages.clone();
            return Ok(Some(
                tokio::task::spawn_blocking(move || {
                    crate::builtin_rules::language_allow_list::evaluate(&snapshot, &languages)
                })
                .await?,
            ));
        }
        if id == architecture::CHECK_ID
            && let Some(facts) = facts.architecture.clone()
        {
            let snapshot = Arc::clone(self.snapshot);
            return Ok(Some(
                tokio::task::spawn_blocking(move || coverage::evaluate(&facts.model, &snapshot))
                    .await?,
            ));
        }
        Ok(None)
    }

    async fn run_rule(
        &self,
        id: &str,
        rule: &RuleSetting,
        facts: &rule_dispatch::Context,
        proofs: &mut BTreeMap<String, ProvenanceFacts>,
    ) -> Result<CheckResult> {
        let catalog = &self.loaded.catalog;
        let proof = match provenance::prepare(
            id,
            rule,
            &catalog.entries[id],
            self.snapshot,
            &self.loaded.evidence,
            self.external,
            self.directory,
        )
        .await
        {
            Ok(proof) => proof,
            Err(result) => return Ok(*result),
        };
        let mut result = rule_dispatch::execute(
            id,
            rule,
            catalog,
            facts,
            proof.as_ref().map(|proof| &proof.facts),
            self.git_facts,
        )
        .await?;
        if let Some(proof) = proof {
            result.execution.artifacts.extend(proof.artifacts);
            result
                .metadata
                .insert("external_provenance".into(), proof.metadata);
            proofs.insert(id.to_owned(), proof.facts);
        }
        Ok(result)
    }

    fn stop_before_dispatch(
        &self,
        check: &CommandCheck,
        selection: &change_selection::Selection,
        satisfied: &BTreeSet<&str>,
    ) -> Option<CheckResult> {
        if !selection.execute {
            let mut result = commands::pending(check);
            result.skip(&selection.reason);
            return Some(result);
        }
        if let Some(result) = commands::missing_environment(check) {
            return Some(result);
        }
        let reason = prerequisite_failure(&check.depends_on, satisfied).or_else(|| {
            (!self.policy_valid).then(|| "Policy validation did not complete".to_owned())
        })?;
        let mut result = commands::pending(check);
        result.block(ExecutionStatus::Blocked, reason);
        Some(result)
    }

    async fn run_command<'a>(
        &'a self,
        command: &CommandCheck,
        facts: &rule_dispatch::Context,
        workspace: Option<&'a (Materialized, InputGuard)>,
        previous: Option<commands::Sequence<'a>>,
    ) -> Result<(ExecutionOutcome, Option<commands::Sequence<'a>>)> {
        let result = match command.operation() {
            PlannedOperation::Manual => {
                manual::execute(
                    command,
                    &self.loaded.plan,
                    self.snapshot,
                    &self.loaded.evidence,
                    self.external,
                    self.directory,
                )
                .await
            }
            PlannedOperation::Compatibility => {
                compatibility::execute(command, self.directory, self.snapshot).await
            }
            PlannedOperation::TestEffectiveness => {
                test_effectiveness::execute(
                    command,
                    self.directory,
                    self.snapshot,
                    &self.loaded.protected_paths,
                    self.options.snapshot_options.max_bytes,
                    self.options.snapshot_options.max_file_bytes,
                )
                .await
            }
            PlannedOperation::Command => {
                let (workspace, guard) = workspace.context("Missing command workspace")?;
                let mut sequence = previous.unwrap_or_else(|| {
                    commands::Sequence::new(guard, workspace.path(), self.snapshot)
                });
                let coverage = command
                    .tool_facts
                    .as_ref()
                    .and_then(|spec| spec.coverage_producer.as_ref())
                    .and_then(|id| facts.coverage.get(id));
                let outcome = sequence.run(command, self.directory, None, coverage).await;
                return Ok((outcome, Some(sequence)));
            }
            PlannedOperation::Rule => anyhow::bail!("A command cannot dispatch a rule"),
        };
        Ok((result.into(), None))
    }
}

fn prerequisite_failure(dependencies: &[String], satisfied: &BTreeSet<&str>) -> Option<String> {
    dependencies
        .iter()
        .find(|id| !satisfied.contains(id.as_str()))
        .map(|id| format!("Prerequisite {id} did not pass"))
}
