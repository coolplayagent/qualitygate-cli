//! Repository policy entries share calendar, identity and attribution validation.
use anyhow::{Context, Result, ensure};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(try_from = "String", into = "String")]
pub struct Expiry {
    iso: String,
    unix_day: i64,
}

impl TryFrom<String> for Expiry {
    type Error = anyhow::Error;
    fn try_from(iso: String) -> Result<Self> {
        let parsed: toml::value::Datetime =
            iso.parse().context("expires_on requires YYYY-MM-DD")?;
        let date = parsed
            .date
            .filter(|_| iso.len() == 10)
            .context("expires_on requires YYYY-MM-DD")?;
        // Count days from March of the preceding leap cycle so February is last.
        let month = i64::from(date.month);
        let year = i64::from(date.year) - i64::from(month <= 2);
        let march_month = (month + 9) % 12;
        let unix_day = year * 365 + year.div_euclid(4) - year.div_euclid(100)
            + year.div_euclid(400)
            + (153 * march_month + 2) / 5
            + i64::from(date.day)
            - 719469;
        Ok(Self { iso, unix_day })
    }
}
impl From<Expiry> for String {
    fn from(value: Expiry) -> Self {
        value.iso
    }
}
impl Expiry {
    pub fn expired(&self, now_seconds: u64) -> bool {
        self.unix_day < (now_seconds / 86400) as i64
    }
    pub fn date(&self) -> &str {
        &self.iso
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Category {
    FalsePositive,
    AcceptedRisk,
    Migration,
    ToolLimitation,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Suppression {
    pub id: String,
    pub rule_id: String,
    #[serde(deserialize_with = "fingerprint")]
    pub fingerprint: String,
    pub category: Category,
    pub reason: String,
    pub owner: Option<String>,
    pub expires_on: Option<Expiry>,
}

/// Match identities using the same canonical spelling as emitted diagnostics.
fn fingerprint<'de, D: serde::Deserializer<'de>>(input: D) -> Result<String, D::Error> {
    let mut value = String::deserialize(input)?;
    value.make_ascii_lowercase();
    if !crate::domain::digest::is_sha256(&value) {
        return Err(serde::de::Error::custom(
            "Expected a sha256 fingerprint and 64 hexadecimal digits",
        ));
    }
    Ok(value)
}

impl Suppression {
    pub fn expired_reason(&self, now: u64) -> Option<String> {
        let date = self.expires_on.as_ref().filter(|date| date.expired(now))?;
        Some(format!(
            "expired suppression {} (owner {}, expires_on {})",
            self.id,
            self.owner.as_deref().unwrap_or("unspecified"),
            date.date()
        ))
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Scope {
    #[serde(default)]
    pub paths: Vec<String>,
    #[serde(default)]
    pub languages: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Exception {
    pub id: String,
    pub rule_id: String,
    pub scope: Scope,
    pub owner: String,
    pub reason: String,
    pub expires_on: Expiry,
    pub approval_ref: Option<String>,
}

pub fn validate(
    rules: &BTreeMap<String, crate::config::RuleSetting>,
    suppressions: &[Suppression],
    exceptions: &[Exception],
) -> Result<()> {
    ensure!(
        suppressions.len() <= 4096 && exceptions.len() <= 256,
        "Policy ledger allows at most 4096 suppressions and 256 exceptions"
    );
    let mut ids = BTreeSet::new();
    let mut fingerprints = BTreeSet::new();
    for s in suppressions {
        validate_entry(&s.id, &s.rule_id, s.owner.as_deref(), &s.reason, rules)?;
        ensure!(ids.insert(&s.id), "Duplicate ledger id: {}", s.id);
        ensure!(
            crate::domain::digest::is_sha256(&s.fingerprint),
            "Suppression {} needs a canonical sha256 fingerprint",
            s.id
        );
        ensure!(
            fingerprints.insert((&s.rule_id, &s.fingerprint)),
            "Duplicate suppression fingerprint for rule {}",
            s.rule_id
        );
    }
    for e in exceptions {
        validate_entry(&e.id, &e.rule_id, Some(&e.owner), &e.reason, rules)?;
        ensure!(ids.insert(&e.id), "Duplicate ledger id: {}", e.id);
        ensure!(
            !e.scope.paths.is_empty() || !e.scope.languages.is_empty(),
            "Exception {} needs a nonempty scope",
            e.id
        );
        crate::snapshot_scope::exclusions::matcher(&e.scope.paths)?;
        let mut names = BTreeSet::new();
        for name in &e.scope.languages {
            ensure!(
                crate::domain::language::named(name).is_some() && names.insert(name),
                "Unknown or repeated exception language {name}"
            );
        }
    }
    Ok(())
}

fn validate_entry(
    id: &str,
    rule: &str,
    owner: Option<&str>,
    reason: &str,
    rules: &BTreeMap<String, crate::config::RuleSetting>,
) -> Result<()> {
    crate::config::validation::validate_id(id)?;
    ensure!(
        rules.contains_key(rule),
        "Unknown policy ledger rule: {rule}"
    );
    ensure!(
        !reason.trim().is_empty() && owner.is_none_or(|owner| !owner.trim().is_empty()),
        "Ledger entry {id} requires a reason and any owner must be nonempty"
    );
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::{Value, json};

    #[test]
    fn utc_expiry_requires_a_calendar_date_and_includes_the_entire_date() {
        for bad in [
            "2023-02-29",
            "2025-2-1",
            "2025-04-31",
            "2025-01-01T00:00:00Z",
            "bad",
        ] {
            assert!(Expiry::try_from(bad.to_owned()).is_err(), "{bad}");
        }
        for (iso, epoch) in [
            ("1970-01-01", 0),
            ("2000-02-29", 951782400),
            ("2024-12-31", 1735603200),
        ] {
            let date = Expiry::try_from(iso.to_owned()).unwrap();
            assert!(!date.expired(epoch + 86399));
            assert!(date.expired(epoch + 86400));
        }
    }

    #[test]
    fn malformed_or_ambiguous_ledger_entries_fail_configuration_loading() {
        let s = json!({"id":"waive","rule_id":"line-ending","fingerprint":format!("sha256:{}", "a".repeat(64)),
            "category":"migration","reason":"temporary"});
        let e = json!({"id":"except","rule_id":"line-ending","scope":{"paths":["legacy/**"]},
            "expires_on":"2099-12-31","owner":"team","reason":"temporary"});
        let valid = |sup: Vec<Value>, ex: Vec<Value>| {
            crate::config::parse(
                &serde_json::to_vec(&json!({
            "schema_version":1,"rules":{"line-ending":{}},"suppressions":sup,"exceptions":ex}))
                .unwrap(),
            )
            .is_ok()
        };
        assert!(valid(vec![s.clone()], vec![e.clone()]));
        for key in ["category", "reason"] {
            let mut changed = s.clone();
            changed.as_object_mut().unwrap().remove(key);
            assert!(!valid(vec![changed], vec![]));
        }
        for (key, value) in [
            ("rule_id", json!("absent")),
            ("reason", json!(" ")),
            ("fingerprint", json!("short")),
            ("category", json!("unknown")),
            ("owner", json!("")),
        ] {
            let mut changed = s.clone();
            changed[key] = value;
            assert!(!valid(vec![changed], vec![]));
        }
        let mut other = s.clone();
        other["id"] = json!("another");
        other["fingerprint"] = json!(format!("SHA256:{}", "A".repeat(64)));
        let normalized: Suppression = serde_json::from_value(other.clone()).unwrap();
        assert_eq!(normalized.fingerprint, s["fingerprint"].as_str().unwrap());
        assert!(!valid(vec![s.clone(), other], vec![]));
        assert!(!valid(vec![s.clone(), s], vec![]));
        for key in ["expires_on", "owner", "reason"] {
            let mut changed = e.clone();
            changed.as_object_mut().unwrap().remove(key);
            assert!(!valid(vec![], vec![changed]));
        }
        for (key, value) in [
            ("rule_id", json!("absent")),
            ("scope", json!({})),
            ("scope", json!({"paths":["../out"]})),
            ("scope", json!({"languages":["unknown"]})),
            ("scope", json!({"languages":["rust","rust"]})),
            ("owner", json!(" ")),
        ] {
            let mut changed = e.clone();
            changed[key] = value;
            assert!(!valid(vec![], vec![changed]));
        }
    }
}
