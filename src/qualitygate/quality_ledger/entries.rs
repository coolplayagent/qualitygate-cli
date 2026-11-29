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
    pub fingerprint: String,
    pub category: Category,
    pub reason: String,
    pub owner: Option<String>,
    pub expires_on: Option<Expiry>,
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
