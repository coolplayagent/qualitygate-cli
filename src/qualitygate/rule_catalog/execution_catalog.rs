//! Bind project rules to an immutable policy without changing the serialized catalog.
use super::catalog::{Catalog, Entry};
use super::custom_validation::RuleProgram;
use super::rule_schema::{self, ValidatedRule};
use crate::config::{Config, parallel, project_inventory};
use anyhow::{Context, Result};
use std::{collections::BTreeMap, sync::Arc};

/// Policy evidence, discovery and historical archives use the original catalog
/// shape. Only the executable view retains the programs compiled for this load.
pub struct ExecutionCatalog {
    definitions: Catalog,
    programs: BTreeMap<String, Arc<RuleProgram>>,
}

impl ExecutionCatalog {
    /// Validate the snapshot's project files and retain their executable programs.
    pub fn load<'a>(
        config: &Config,
        files: impl IntoIterator<Item = (&'a str, &'a [u8])>,
    ) -> Result<Self> {
        let mut definitions = Catalog::builtins(config)?;
        let projects =
            project_inventory::parse_with(config, files, parallel::jobs(), |origin, rule| {
                (origin, rule)
            })?;
        let mut programs = BTreeMap::new();
        for (id, (origin, rule)) in projects {
            programs.insert(id.clone(), rule.program());
            definitions
                .entries
                .insert(id, Entry::project(origin, rule.into_definition()));
        }
        Ok(Self {
            definitions,
            programs,
        })
    }

    /// Historical catalogs contain plain declarations. Never accept executable
    /// state from an archive, even when the archive has been authenticated.
    pub fn from_frozen(definitions: Catalog) -> Result<Self> {
        let mut programs = BTreeMap::new();
        for (id, entry) in &definitions.entries {
            entry.check_identity(id)?;
            if let Some(rule) = &entry.custom {
                let checked = rule_schema::prepare_frozen(rule)
                    .with_context(|| format!("Invalid frozen rule: {id}"))?;
                programs.insert(id.clone(), checked.program());
            }
        }
        Ok(Self {
            definitions,
            programs,
        })
    }

    /// The two views borrow a single immutable definition. A built-in has no
    /// project rule. An absent entry or missing executable program is an error.
    pub fn entry(&self, id: &str) -> Result<(&Entry, Option<ValidatedRule<'_>>)> {
        let entry = self
            .definitions
            .entries
            .get(id)
            .with_context(|| format!("Unknown or unavailable rule: {id}"))?;
        let rule = entry
            .custom
            .as_ref()
            .map(|definition| ValidatedRule::selected(definition, self.programs.get(id)))
            .transpose()?;
        Ok((entry, rule))
    }
}

impl std::ops::Deref for ExecutionCatalog {
    type Target = Catalog;

    fn deref(&self) -> &Catalog {
        &self.definitions
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::rule_catalog::custom_validation::{RuleBody, V2Program};
    use serde_json::json;

    fn catalog() -> ExecutionCatalog {
        let config = Config {
            custom_rules: Some("qualitygate/rules".into()),
            ..Default::default()
        };
        let bytes = serde_json::to_vec(&json!({
            "schema_version":2,"id":"paths","version":1,
            "source":{"document":"AGENTS.md","section":"Files",
                "content_hash":crate::domain::digest::sha256(b"Files")},
            "requires_capabilities":["files"],"when":{"entity":"file","change":"all"},
            "expression":{"op":"all","input":{"op":"entities"},"predicate":{
                "op":"matches","pattern":"^src/","value":{"op":"field","name":"path"}
            }},
            "fix":"Check the selected paths"
        }))
        .unwrap();
        ExecutionCatalog::load(
            &config,
            [("qualitygate/rules/paths.yaml", bytes.as_slice())],
        )
        .unwrap()
    }

    fn program(catalog: &ExecutionCatalog) -> Arc<V2Program> {
        let (_, rule) = catalog.entry("paths").unwrap();
        let rule = rule.unwrap();
        let RuleBody::V2(program) = RuleBody::from_validated(&rule) else {
            panic!("expected the prepared V2 tree")
        };
        Arc::clone(program)
    }

    #[test]
    fn repeated_selection_shares_the_tree_and_patterns_only_within_one_load() {
        let live = catalog();
        let tree = program(&live);
        let (_, checks) = tree.parts();
        assert!(checks.requires_path);
        assert!(checks.patterns["^src/"].is_match("src/lib.rs"));
        assert!(Arc::ptr_eq(&tree, &program(&live)));
        let restored = ExecutionCatalog::from_frozen((*live).clone()).unwrap();
        let other = program(&restored);
        assert!(!Arc::ptr_eq(&tree, &other));
        assert!(Arc::ptr_eq(&other, &program(&restored)));
        let weak = Arc::downgrade(&tree);
        drop(tree);
        drop(live);
        assert!(weak.upgrade().is_none());
    }

    #[test]
    fn a_missing_prepared_tree_cannot_fall_back_to_the_raw_evaluator() {
        let mut catalog = catalog();
        catalog.programs.clear();
        let error = catalog.entry("paths").unwrap_err();
        assert!(error.to_string().contains("prepared V2 expression"));
    }

    #[test]
    fn restoring_an_editable_catalog_checks_expression_bounds_before_projection() {
        use crate::rule_catalog::{operator::MAX_DEPTH, operator_v3::Expr};
        let mut definitions = (*catalog()).clone();
        let mut expression = Expr::Bool { value: true };
        for _ in 0..MAX_DEPTH {
            expression = Expr::Not {
                arg: Box::new(expression),
            };
        }
        let entry = definitions.entries.get_mut("paths").unwrap();
        entry.custom.as_mut().unwrap().expression = Some(expression.clone());
        ExecutionCatalog::from_frozen(definitions.clone()).unwrap();

        let entry = definitions.entries.get_mut("paths").unwrap();
        let rule = entry.custom.as_mut().unwrap();
        rule.expression = Some(Expr::Not {
            arg: Box::new(expression),
        });
        // The expression boundary must win even over an independent schema error.
        rule.language = vec!["rust".into(), "rust".into()];
        let error = ExecutionCatalog::from_frozen(definitions)
            .err()
            .expect("over-depth expression");
        assert!(format!("{error:#}").contains("depth 16"), "{error:#}");
    }

    fn versioned_rule(version: u32, id: &str) -> Vec<u8> {
        let mut rule = json!({
            "schema_version":version,"id":id,"version":1,
            "source":{"document":"AGENTS.md","section":"Files",
                "content_hash":crate::domain::digest::sha256(b"Files")},
            "requires_capabilities":["files"],"when":{"entity":"file","change":"all"},
            "applies_to":{"paths":["src/**"]},
            "then":{"name_pattern":"^src/","forbid_pattern":"deprecated","require_pattern":"pub"},
            "fix":"Check the selected paths"
        });
        if version >= 3 {
            rule["sources"] = json!({"docs":{"when":{"entity":"file","change":"all"},
                "requires_capabilities":["files"],"applies_to":{"paths":["docs/**"]}}});
        }
        if version >= 2 {
            let key = if version == 4 {
                "assertion"
            } else {
                "expression"
            };
            rule[key] = json!({"op":"all","input":{"op":"entities"},"predicate":{
                "op":"matches","pattern":"[.]rs$","value":{"op":"field","name":"path"}}});
        }
        serde_json::to_vec(&rule).unwrap()
    }

    #[test]
    fn all_versions_reuse_only_their_own_prepared_selectors_and_assertions() {
        use crate::rule_catalog::custom_validation::{Selector, SubjectPatterns};
        use std::borrow::Cow;
        let config = Config {
            custom_rules: Some("rules".into()),
            ..Default::default()
        };
        for version in 1..=4 {
            let bytes = versioned_rule(version, "inventory");
            let other = versioned_rule(version, "other");
            let live = ExecutionCatalog::load(
                &config,
                [
                    ("rules/b.yaml", bytes.as_slice()),
                    ("rules/a.yaml", other.as_slice()),
                ],
            )
            .unwrap();
            let restored = ExecutionCatalog::from_frozen((*live).clone()).unwrap();
            let program = Arc::downgrade(&live.programs["inventory"]);
            for catalog in [&live, &restored] {
                let select = || catalog.entry("inventory").unwrap().1.unwrap();
                let first = select();
                let next = select();
                assert!(Arc::ptr_eq(&first.program(), &next.program()));
                assert!(std::ptr::eq(
                    SubjectPatterns::from_validated(&first),
                    SubjectPatterns::from_validated(&next)
                ));
                let primary = Selector::validated_primary(&first).paths().unwrap();
                assert!(matches!(primary, Cow::Borrowed(_)) && primary.is_match("src/main.rs"));
                if version >= 3 {
                    let docs = Selector::validated_named(&next, "docs")
                        .unwrap()
                        .paths()
                        .unwrap();
                    assert!(matches!(docs, Cow::Borrowed(_)) && docs.is_match("docs/main.md"));
                    assert!(!docs.is_match("src/main.rs") && !primary.is_match("docs/main.md"));
                }
                let matches = match RuleBody::from_validated(&first) {
                    RuleBody::V1 => version == 1,
                    RuleBody::V2(v2) => v2.parts().1.requires_path,
                    RuleBody::V3(v3) => {
                        v3.path_sources.contains("entities")
                            && v3.patterns["[.]rs$"].is_match("a.rs")
                    }
                    RuleBody::V4(v4) => {
                        v4.required_fields["entities"]
                            .contains(&crate::rule_catalog::operator_v4::Field::Path)
                            && v4.patterns["[.]rs$"].is_match("a.rs")
                    }
                };
                assert!(matches);
                let definition = first.definition();
                assert!(ValidatedRule::selected(definition, None).is_err());
                assert!(
                    ValidatedRule::selected(definition, catalog.programs.get("other")).is_err()
                );
                let mut wrong_revision = definition.clone();
                wrong_revision.version += 1;
                assert!(
                    ValidatedRule::selected(&wrong_revision, catalog.programs.get("inventory"))
                        .is_err()
                );
            }
            assert!(!Arc::ptr_eq(
                &live.programs["inventory"],
                &restored.programs["inventory"]
            ));
            drop(live);
            assert!(program.upgrade().is_none());
        }
    }
}
