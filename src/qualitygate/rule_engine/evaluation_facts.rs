//! Borrowed facts for one rule, acquired and bound by the application.

use crate::{config::RuleSetting, domain::CheckResult, snapshot::Snapshot};
use anyhow::{Result, bail};

/// Identifies the local policy when a scoped edit can affect graph evaluation.
pub struct LocalGraphPolicy {
    pub path: String,
    pub digest: String,
    pub profile: String,
}

/// The immutable inventory used by both selected and archived policy runs.
pub struct ArchitectureFacts {
    pub model: crate::architecture_model::inventory::Compiled,
    pub local_config: Option<LocalGraphPolicy>,
}

impl ArchitectureFacts {
    /// Only changes to the selected policy bytes can choose a whole-graph witness.
    pub fn changed_policy_path(
        &self,
        snapshot: &crate::snapshot::Snapshot,
        id: &str,
    ) -> Option<&str> {
        let config = self.local_config.as_ref()?;
        [
            (self.model.path(), self.model.digest()),
            (config.path.as_str(), config.digest.as_str()),
        ]
        .into_iter()
        .find_map(|(path, digest)| {
            if !snapshot.changes.contains_key(path) || !snapshot.feedback_includes(path) {
                return None;
            }
            let file = snapshot.files.get(path)?;
            if crate::domain::digest::sha256(&file.bytes) != digest {
                return None;
            }
            let Some(base) = snapshot.base_files.get(path) else {
                return Some(path);
            };
            if base.bytes == file.bytes {
                return None;
            }
            if path != self.model.path()
                && !crate::config::runtime::graph_configuration_changed(
                    &base.bytes,
                    &file.bytes,
                    id,
                    &config.profile,
                )
            {
                return None;
            }
            Some(path)
        })
    }
}

pub struct RuleFacts<'a, P = crate::domain::ProjectFacts> {
    pub tool_facts: Option<
        &'a std::collections::BTreeMap<
            String,
            std::sync::Arc<crate::tool_evidence::contracts::ToolFacts>,
        >,
    >,
    pub syntax: Option<&'a crate::adapters::syntax::Cache>,
    pub projects: &'a [P],
    pub provenance: Option<&'a crate::adapters::provenance::ProvenanceFacts>,
    pub git_trailers: Option<&'a crate::adapters::git_trailers::GitFacts>,
}

pub type BorrowedRuleFacts<'a> = RuleFacts<'a, &'a crate::domain::ProjectFacts>;

impl<P> Default for RuleFacts<'_, P> {
    fn default() -> Self {
        Self {
            projects: &[],
            tool_facts: None,
            syntax: None,
            provenance: None,
            git_trailers: None,
        }
    }
}

impl<P> RuleFacts<'_, P> {
    /// Both rule families require the same snapshot and rule identity before
    /// they can use externally supplied provenance or Git evidence.
    pub(crate) fn bind_evidence(
        &self,
        snapshot: &Snapshot,
        setting: &RuleSetting,
        result: &mut CheckResult,
    ) -> Result<()> {
        if let Some(provenance) = self.provenance {
            provenance.ensure_binding(snapshot, &result.id)?;
        } else if setting.provenance.is_some() {
            bail!("Configured provenance evidence is unavailable");
        }
        if let Some(git) = self.git_trailers {
            git.ensure_binding(snapshot)?;
            result
                .metadata
                .insert("git_trailers".into(), git.evidence().clone());
        }
        Ok(())
    }
}

impl RuleFacts<'_> {
    pub(crate) fn with_borrowed_projects<R>(
        &self,
        evaluate: impl FnOnce(&BorrowedRuleFacts<'_>) -> R,
    ) -> R {
        let projects: Vec<_> = self.projects.iter().collect();
        evaluate(&RuleFacts {
            projects: &projects,
            tool_facts: self.tool_facts,
            syntax: self.syntax,
            provenance: self.provenance,
            git_trailers: self.git_trailers,
        })
    }
}
