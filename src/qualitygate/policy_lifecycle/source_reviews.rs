//! Deterministic review subjects, independent of review assertions and the I/O layer.
use crate::config::Config;
use crate::config::RuleSetting;
use crate::config::catalog::Catalog;
use crate::config::catalog::Entry;
use crate::domain::SourceReviewEvidence;
use anyhow::{Context, Result, bail};
use std::collections::BTreeMap;

pub fn binding(id: &str, entry: &Entry, setting: &RuleSetting) -> Result<Option<String>> {
    review_binding(id, entry, setting, None)
}

// The v1 digest included the CLI release. Only accept a historical digest if
// the exact same reviewed subject reproduces it under a published v1 salt.
const V1_RELEASES: &[&str] = &[
    "1.7.3", "1.7.2", "1.7.1", "1.7.0", "1.6.0", "1.5.0", "1.4.0", "1.3.0", "1.2.0", "1.1.0",
    "1.0.2", "1.0.1", "1.0.0", "0.5.9", "0.5.8", "0.5.7", "0.5.6", "0.5.5", "0.5.4", "0.5.3",
    "0.5.2", "0.5.1", "0.5.0", "0.4.0", "0.3.0",
];

fn review_binding(
    id: &str,
    entry: &Entry,
    setting: &RuleSetting,
    recorded: Option<&str>,
) -> Result<Option<String>> {
    if setting.source.is_none() && entry.custom.is_none() {
        return Ok(None);
    }
    let mut subject = serde_json::json!({
        "binding_version":2, "id":id, "definition":entry, "configuration":setting,
    });
    subject.sort_all_objects();
    let current = crate::domain::digest::sha256(&serde_json::to_vec(&subject)?);
    if let Some(previous) = recorded
        && previous != current
    {
        // Preserve the historical field order for builds using preserve_order.
        let mut legacy = serde_json::json!({
            "binding_version":1, "engine_version":"", "id":id, "definition":entry, "configuration":setting,
        });
        let mut sorted = legacy.clone();
        sorted.sort_all_objects();
        let has_other_order = serde_json::to_vec(&sorted)? != serde_json::to_vec(&legacy)?;
        if matches_v1_release(&mut sorted, previous)?
            || (has_other_order && matches_v1_release(&mut legacy, previous)?)
        {
            return Ok(Some(previous.to_owned()));
        }
    }
    Ok(Some(current))
}

fn matches_v1_release(subject: &mut serde_json::Value, recorded: &str) -> Result<bool> {
    for release in V1_RELEASES {
        subject["engine_version"] = (*release).into();
        if crate::domain::digest::sha256(&serde_json::to_vec(subject)?) == recorded {
            return Ok(true);
        }
    }
    Ok(false)
}

pub fn evidence(
    config: &Config,
    catalog: &Catalog,
) -> Result<BTreeMap<String, SourceReviewEvidence>> {
    let mut result = BTreeMap::new();
    for (id, setting) in &config.rules {
        let entry = catalog
            .entries
            .get(id)
            .with_context(|| format!("Unknown rule in source review: {id}"))?;
        let record = config.source_reviews.get(id);
        if let Some(digest) = review_binding(
            id,
            entry,
            setting,
            record.map(|r| r.binding_digest.as_str()),
        )? {
            result.insert(
                id.clone(),
                SourceReviewEvidence::new(digest, record.cloned()),
            );
        }
    }
    for id in config.source_reviews.keys() {
        if !result.contains_key(id) {
            bail!("Source review has no configured source-bound rule: {id}");
        }
    }
    Ok(result)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn duplicate_review_keys_cannot_replace_an_earlier_record() {
        let digest = format!("sha256:{}", "1".repeat(64));
        let review = format!(
            "{{id: review, reviewer: team, reference: PR-1, resolution: initial_mapping, rationale: Reviewed, binding_digest: {digest}}}"
        );
        let yaml = format!(
            "schema_version: 1\nrules:\n  line-ending:\n    source: {{document: AGENTS.md, section: Rules, content_hash: {digest}}}\nsource_reviews:\n  line-ending: {review}\n  line-ending: {}\n",
            review.replace("PR-1", "PR-2")
        );
        assert!(crate::config::parse(yaml.as_bytes()).is_err());
        let duplicate_rule = "schema_version: 1\nrules:\n  line-ending: {required: true}\n  line-ending: {required: false}\n";
        assert!(crate::config::parse(duplicate_rule.as_bytes()).is_err());
        let nested = "schema_version: 1\nrules:\n  diff-size:\n    parameters: {max_added_lines: 1, max_added_lines: 100000}\n";
        assert!(crate::config::parse(nested.as_bytes()).is_err());
    }
    #[test]
    fn binding_covers_effective_rule_settings_definition_and_source_without_review_cycles() {
        let config = crate::config::parse(format!("schema_version: 1\nrules:\n  line-ending:\n    source: {{document: AGENTS.md, section: Rules, content_hash: sha256:{}}}\n", "1".repeat(64)).as_bytes()).unwrap();
        let catalog = Catalog::load(&config, std::iter::empty()).unwrap();
        let mut config = catalog.resolve(&config).unwrap();
        let initial = evidence(&config, &catalog).unwrap()["line-ending"]
            .expected_binding_digest
            .clone();
        let record = crate::domain::SourceReview {
            id: "review".into(),
            reviewer: "team".into(),
            reference: "PR-1".into(),
            resolution: crate::domain::ReviewResolution::InitialMapping,
            rationale: "Matches the source".into(),
            binding_digest: initial.clone(),
        };
        config.source_reviews.insert("line-ending".into(), record);
        assert_eq!(
            evidence(&config, &catalog).unwrap()["line-ending"].status,
            crate::domain::ReviewStatus::Bound
        );
        let old_subject = serde_json::json!({
            "binding_version": 1, "engine_version": "1.7.2", "id": "line-ending",
            "definition": catalog.entries["line-ending"], "configuration": config.rules["line-ending"],
        });
        let old_digest = crate::domain::digest::sha256(&serde_json::to_vec(&old_subject).unwrap());
        let mut legacy = config.clone();
        legacy
            .source_reviews
            .get_mut("line-ending")
            .unwrap()
            .binding_digest = old_digest;
        assert_eq!(
            evidence(&legacy, &catalog).unwrap()["line-ending"].status,
            crate::domain::ReviewStatus::Bound
        );
        for key in ["required", "enabled", "severity", "depends_on", "source"] {
            let mut value = serde_json::to_value(&config.rules["line-ending"]).unwrap();
            value[key] = match key {
                "required" | "enabled" => serde_json::json!(false),
                "severity" => serde_json::json!("warning"),
                "depends_on" => serde_json::json!(["prepare"]),
                _ => {
                    serde_json::json!({"document":"AGENTS.md","section":"Rules","content_hash":format!("sha256:{}","2".repeat(64))})
                }
            };
            let setting = serde_json::from_value(value).unwrap();
            assert_ne!(
                binding("line-ending", &catalog.entries["line-ending"], &setting)
                    .unwrap()
                    .unwrap(),
                initial,
                "{key}"
            );
        }
        let mut changed = catalog.entries["line-ending"].clone();
        changed.builtin.as_mut().unwrap().version += 1;
        assert_ne!(
            binding("line-ending", &changed, &config.rules["line-ending"])
                .unwrap()
                .unwrap(),
            initial
        );
        assert!(
            evidence(
                &config,
                &Catalog {
                    entries: BTreeMap::new()
                }
            )
            .is_err()
        );
        config
            .source_reviews
            .get_mut("line-ending")
            .unwrap()
            .reviewer = "other".into();
        assert_eq!(
            evidence(&config, &catalog).unwrap()["line-ending"].expected_binding_digest,
            initial
        );
    }
}
