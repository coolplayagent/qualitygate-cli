use crate::architecture_model::model as architecture;
use crate::config::*;
use anyhow::{Context, Result, bail};
use std::collections::{BTreeMap, BTreeSet};

/// Execution mode resolved during planning; tools remain command output contracts.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PlannedOperation {
    Rule,
    Command,
    Manual,
    Compatibility,
    TestEffectiveness,
}

#[derive(Debug, Clone)]
pub struct Plan {
    pub suppressions: Vec<crate::config::ledger::Suppression>,
    pub exceptions: Vec<crate::config::ledger::Exception>,
    pub languages: Vec<String>,
    pub rules: BTreeMap<String, RuleSetting>,
    pub commands: Vec<CommandCheck>,
    pub order: Vec<String>,
    pub required: Vec<String>,
    pub pending_delivery: Vec<String>,
    pub task_id: Option<String>,
    pub acceptance: BTreeMap<String, String>,
    pub acceptance_descriptions: BTreeMap<String, String>,
    pub constraints: Vec<crate::domain::constraint::Constraint>,
    pub agent_obligations: Vec<crate::domain::agent_contract::Obligation>,
}

pub fn parse_task(bytes: &[u8]) -> Result<TaskContract> {
    if bytes.len() > MAX_CONFIG_BYTES {
        bail!("Task contract exceeds configuration budget");
    }
    let task: TaskContract = crate::check_planning::runtime_validation::decode(bytes)?;
    validate_task(&task)?;
    Ok(task)
}

fn validate_task(task: &TaskContract) -> Result<()> {
    if task.schema_version != 1 || task.task_id.trim().is_empty() || task.acceptance.is_empty() {
        bail!("Task contract needs schema_version 1, task_id and acceptance items");
    }
    let mut ids = BTreeSet::new();
    for item in &task.acceptance {
        validation::validate_id(&item.id)?;
        if !ids.insert(&item.id) || item.description.trim().is_empty() {
            bail!("Task acceptance IDs must be unique and descriptions nonempty");
        }
    }
    Ok(())
}

impl CommandCheck {
    pub fn operation(&self) -> PlannedOperation {
        if self.kind == CheckKind::Manual {
            PlannedOperation::Manual
        } else if self.compatibility.is_some() {
            PlannedOperation::Compatibility
        } else if self.test_effectiveness.is_some() {
            PlannedOperation::TestEffectiveness
        } else {
            PlannedOperation::Command
        }
    }
}

impl Plan {
    pub fn operation(&self, id: &str) -> Option<PlannedOperation> {
        if self.rules.contains_key(id) {
            return Some(PlannedOperation::Rule);
        }
        self.commands
            .iter()
            .find(|command| command.id == id)
            .map(CommandCheck::operation)
    }

    pub fn build(config: &Config, task: Option<&TaskContract>, profile: &str) -> Result<Self> {
        if !["quick", "full"].contains(&profile) {
            bail!("Unknown profile: {profile}");
        }
        let mut combined = config.clone();
        let mut acceptance = BTreeMap::new();
        let mut acceptance_descriptions = BTreeMap::new();
        if let Some(task) = task {
            validate_task(task)?;
            for item in &task.acceptance {
                let v = &item.verification;
                combined.checks.push(CommandCheck {
                    id: v.check_id.clone(),
                    when_changed: None,
                    required_env: v.required_env.clone(),
                    kind: v.kind,
                    argv: v.argv.clone(),
                    cwd: v.cwd.clone(),
                    timeout_seconds: v.timeout_seconds,
                    required: item.required,
                    severity: item.severity,
                    depends_on: v.depends_on.clone(),
                    reports: v.reports.clone(),
                    projects: v.projects.clone(),
                    tool_facts: v.tool_facts.clone(),
                    expected_exit_code: v.expected_exit_code,
                    findings_exit_codes: v.findings_exit_codes.clone(),
                    tools: v.tools.clone(),
                    required_args: v.required_args.clone(),
                    evidence_file: v.evidence_file.clone(),
                    compatibility: v.compatibility.clone(),
                    test_effectiveness: v.test_effectiveness.clone(),
                });
                if let Some(full) = combined.profiles.get_mut("full") {
                    full.include.push(v.check_id.clone());
                }
                acceptance.insert(item.id.clone(), v.check_id.clone());
                acceptance_descriptions.insert(item.id.clone(), item.description.clone());
            }
        }
        validation::validate(&combined)?;
        let all_required: BTreeSet<String> = combined
            .rules
            .iter()
            .filter(|(_, rule)| rule.enabled && rule.required)
            .map(|(id, _)| id.clone())
            .chain(
                combined
                    .checks
                    .iter()
                    .filter(|check| check.required)
                    .map(|check| check.id.clone()),
            )
            .collect();
        let selected: BTreeSet<String> = if let Some(profile) = combined.profiles.get(profile) {
            profile.include.iter().cloned().collect()
        } else if profile == "quick" {
            combined.rules.keys().cloned().collect()
        } else {
            combined
                .rules
                .keys()
                .cloned()
                .chain(combined.checks.iter().map(|check| check.id.clone()))
                .collect()
        };
        let needed = crate::check_planning::dependencies::Graph::new(
            combined
                .rules
                .iter()
                .map(|(id, rule)| (id.as_str(), rule.depends_on.as_slice()))
                .chain(
                    combined
                        .checks
                        .iter()
                        .map(|check| (check.id.as_str(), check.depends_on.as_slice())),
                ),
        )?
        .closure(&selected)?;
        let rules: BTreeMap<_, _> = combined
            .rules
            .into_iter()
            .filter(|(id, rule)| rule.enabled && needed.contains(id))
            .collect();
        let commands: Vec<_> = combined
            .checks
            .into_iter()
            .filter(|check| needed.contains(&check.id))
            .collect();
        let mut order = crate::check_planning::dependencies::Graph::new(
            rules
                .iter()
                .map(|(id, rule)| (id.as_str(), rule.depends_on.as_slice()))
                .chain(
                    commands
                        .iter()
                        .map(|check| (check.id.as_str(), check.depends_on.as_slice())),
                ),
        )
        .context("Check depends on a disabled or unavailable prerequisite")?
        .order()?;
        let ordered: BTreeSet<_> = order.iter().cloned().collect();
        let mut required: Vec<_> = all_required.intersection(&ordered).cloned().collect();
        let pending_delivery = all_required.difference(&ordered).cloned().collect();
        if !config.languages.is_empty() {
            let id = crate::domain::language::ALLOW_LIST_CHECK;
            order.push(id.into());
            required.push(id.into());
        }
        if config.architecture.is_some() {
            order.push(architecture::CHECK_ID.into());
            required.push(architecture::CHECK_ID.into());
        }
        if !config.constraints.is_empty() {
            order.push(crate::domain::constraint::CHECK_ID.into());
            if config.constraints.iter().any(|c| c.required) {
                required.push(crate::domain::constraint::CHECK_ID.into());
            }
        }
        Ok(Self {
            languages: config.languages.clone(),
            exceptions: config.exceptions.clone(),
            suppressions: config.suppressions.clone(),
            constraints: config.constraints.clone(),
            agent_obligations: config.agent_obligations.clone(),
            rules,
            commands,
            order,
            required,
            pending_delivery,
            task_id: task.map(|task| task.task_id.clone()),
            acceptance,
            acceptance_descriptions,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn architecture_is_a_required_synthetic_check_in_both_profiles() {
        let yaml = br#"
schema_version: 1
architecture: {path: architecture.yaml, source_paths: ['src/**'], require_mapping: false}
checks:
  - {id: verify, argv: [git, --version]}
constraints:
  - schema_version: 1
    id: architecture-review
    version: 1
    statement: Review the design
    required: false
    source: {document: GUIDE.md, section: Architecture, content_hash: 'sha256:aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa'}
    realization: {kind: unsupported, reason: manual review, evidence_owner: reviewer}
"#;
        let config = crate::config::parse(yaml).unwrap();
        for profile in ["quick", "full"] {
            let plan = Plan::build(&config, None, profile).unwrap();
            assert!(plan.order.ends_with(&[
                architecture::CHECK_ID.into(),
                crate::domain::constraint::CHECK_ID.into(),
            ]));
            assert!(plan.required.iter().any(|id| id == architecture::CHECK_ID));
            assert!(
                !plan
                    .pending_delivery
                    .iter()
                    .any(|id| id == architecture::CHECK_ID)
            );
        }
    }

    #[test]
    fn reusable_planning_validates_task_contracts_without_requiring_yaml_loading() {
        let config =
            crate::config::parse(b"schema_version: 1\nrules: {line-ending: {}}\n").unwrap();
        let valid = json!({"schema_version":1,"task_id":"behavior","acceptance":[{
            "id":"condition","description":"Observable condition","verification":{"check_id":"verify","argv":["git","--version"]}
        }]});
        let task: TaskContract = serde_json::from_value(valid.clone()).unwrap();
        assert!(Plan::build(&config, Some(&task), "full").is_ok());
        for field in [
            "schema",
            "task_id",
            "empty",
            "id",
            "description",
            "duplicate",
        ] {
            let mut value = valid.clone();
            match field {
                "schema" => value["schema_version"] = json!(2),
                "task_id" => value["task_id"] = json!(" "),
                "empty" => value["acceptance"] = json!([]),
                "id" => value["acceptance"][0]["id"] = json!("invalid id"),
                "description" => value["acceptance"][0]["description"] = json!(""),
                _ => {
                    let mut other = value["acceptance"][0].clone();
                    other["verification"]["check_id"] = json!("another-check");
                    value["acceptance"].as_array_mut().unwrap().push(other);
                }
            }
            let task = serde_json::from_value(value).unwrap();
            for profile in ["quick", "full"] {
                assert!(
                    Plan::build(&config, Some(&task), profile).is_err(),
                    "{field}, {profile}"
                );
            }
        }
    }
}
