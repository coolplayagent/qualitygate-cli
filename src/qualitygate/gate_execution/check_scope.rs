//! Explicit verification scope; independent from the selected check profile.
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CheckScope {
    Delivery,
    #[default]
    Repository,
}

impl CheckScope {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Delivery => "delivery",
            Self::Repository => "repository",
        }
    }
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct ScopeEvidence {
    pub mode: CheckScope,
    pub exclude: Vec<String>,
    pub excluded_paths: Vec<String>,
    #[serde(default)]
    pub resource_exclusions: crate::domain::resource_exclusions::Evidence,
    pub changed_files: Vec<String>,
    pub changed_lines: usize,
    pub execution_context_digest: String,
    pub empty_delivery: bool,
}

impl ScopeEvidence {
    /// Full snapshots record complete, ordered inventories. A preflight sample
    /// cannot stand in for the input selection of a persisted check.
    pub(crate) fn matches_context(&self, content_digest: &str) -> bool {
        use crate::domain::resource_exclusions::{CLASSIFIER_VERSION, Reason, reason};

        fn ordered(paths: &[String]) -> bool {
            paths.first().is_none_or(|path| !path.is_empty())
                && paths.windows(2).all(|pair| pair[0] < pair[1])
        }

        let evidence = &self.resource_exclusions;
        if self.execution_context_digest != content_digest
            || self.empty_delivery != self.changed_files.is_empty()
            || (self.empty_delivery && self.changed_lines != 0)
            || !ordered(&self.changed_files)
            || !ordered(&self.excluded_paths)
            || evidence.classifier_version != CLASSIFIER_VERSION
            || evidence.details_truncated
            || evidence.default_excluded_count != evidence.default_excluded_paths.len()
            || evidence.explicit_excluded_count != evidence.explicit_excluded_paths.len()
            || (evidence.explicit_excluded_count != 0 && self.exclude.is_empty())
        {
            return false;
        }

        // The two reasons partition the sorted exclusion list. Merge them in
        // one pass without copying paths or building a second inventory.
        let mut explicit = evidence.explicit_excluded_paths.iter().peekable();
        let mut default = evidence.default_excluded_paths.iter().peekable();
        let mut changed = self.changed_files.iter().peekable();
        for path in &self.excluded_paths {
            while changed.next_if(|name| *name < path).is_some() {}
            if changed.peek() == Some(&path) {
                return false;
            }
            if explicit.next_if(|name| *name == path).is_none()
                && (default.next_if(|name| *name == path).is_none()
                    || reason(path, evidence.policy.enabled, false, false)
                        != Some(Reason::UnstructuredDocument))
            {
                return false;
            }
        }
        explicit.next().is_none() && default.next().is_none()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::domain::resource_exclusions::Reason;

    #[test]
    fn selected_changes_and_resource_exclusions_must_form_disjoint_complete_inventories() {
        let mut evidence = ScopeEvidence {
            mode: CheckScope::Delivery,
            execution_context_digest: "context".into(),
            changed_files: vec!["a.rs".into(), "g.rs".into()],
            // Deletions and renames may have no added lines.
            changed_lines: 0,
            exclude: vec!["*.tmp".into()],
            excluded_paths: vec!["b.pdf".into(), "c.tmp".into(), "f.PNG".into()],
            ..Default::default()
        };
        evidence.resource_exclusions.policy.enabled = true;
        evidence
            .resource_exclusions
            .record("b.pdf", Reason::UnstructuredDocument, 10);
        evidence
            .resource_exclusions
            .record("c.tmp", Reason::Explicit, 10);
        evidence
            .resource_exclusions
            .record("f.PNG", Reason::UnstructuredDocument, 10);
        assert!(evidence.matches_context("context"));
        assert!(!evidence.matches_context("other"));
        let edits: &[fn(&mut ScopeEvidence)] = &[
            |s| s.changed_files.swap(0, 1),
            |s| s.changed_files[0].clear(),
            |s| s.changed_files[0] = "b.pdf".into(),
            |s| s.changed_files[0] = "g.rs".into(),
            |s| s.empty_delivery = true,
            |s| s.excluded_paths.swap(0, 1),
            |s| s.excluded_paths.truncate(2),
            |s| s.exclude.clear(),
            |s| s.resource_exclusions.details_truncated = true,
            |s| s.resource_exclusions.classifier_version += 1,
            |s| s.resource_exclusions.explicit_excluded_count += 1,
            |s| s.resource_exclusions.default_excluded_count += 1,
            |s| s.resource_exclusions.default_excluded_paths.swap(0, 1),
            |s| s.resource_exclusions.policy.enabled = false,
            |s| {
                s.excluded_paths[0] = "b.rs".into();
                s.resource_exclusions.default_excluded_paths[0] = "b.rs".into();
            },
        ];
        for (i, edit) in edits.iter().enumerate() {
            let mut changed = evidence.clone();
            edit(&mut changed);
            assert!(!changed.matches_context("context"), "edit {i}");
        }
    }
}
