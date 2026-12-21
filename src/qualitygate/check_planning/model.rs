//! YAML schema version 1. Unknown fields are errors, never silently ignored.

use crate::domain::Severity;
pub use crate::domain::constraint::Source;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

pub const RULESETS: &[&str] = &[
    "core",
    "shared",
    "lang-java",
    "lang-python",
    "lang-typescript",
    "lang-go",
    "lang-c",
    "lang-cpp",
    "lang-rust",
    "lang-shell",
    "lang-yaml",
];

fn schema_one() -> u32 {
    1
}

fn yes() -> bool {
    true
}
// Absence inherits the default. A present value must name a severity.
fn explicit_severity<'de, D: serde::Deserializer<'de>>(
    deserializer: D,
) -> Result<Option<Severity>, D::Error> {
    Severity::deserialize(deserializer).map(Some)
}

fn timeout() -> u64 {
    300
}
fn tool_timeout() -> u64 {
    10
}
fn dot() -> String {
    ".".into()
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Config {
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub suppressions: Vec<crate::config::ledger::Suppression>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub exceptions: Vec<crate::config::ledger::Exception>,
    pub schema_version: u32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub architecture: Option<crate::architecture_model::model::Settings>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub constraints: Vec<crate::domain::constraint::Constraint>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub agent_obligations: Vec<crate::domain::agent_contract::Obligation>,
    #[serde(
        default,
        skip_serializing_if = "crate::domain::runtime::Requirements::is_empty"
    )]
    pub requires: crate::domain::runtime::Requirements,
    #[serde(default)]
    pub exclude: Vec<String>,
    #[serde(default)]
    pub unstructured_documents: crate::domain::resource_exclusions::Policy,
    #[serde(default)]
    pub languages: Vec<String>,
    #[serde(default)]
    pub rulesets: Vec<String>,
    #[serde(default)]
    pub rules: BTreeMap<String, RuleSetting>,
    /// None inherits the starter categories; Some is the complete mutable registry.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub categories: Option<BTreeMap<String, crate::config::categories::Category>>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub rule_categories: BTreeMap<String, crate::domain::CategoryMembership>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub rule_lifecycle: BTreeMap<String, crate::domain::rule_lifecycle::RuleLifecycle>,
    #[serde(default)]
    pub checks: Vec<CommandCheck>,
    #[serde(default)]
    pub profiles: BTreeMap<String, Profile>,
    #[serde(default)]
    pub custom_rules: Option<String>,
    #[serde(default)]
    pub verification_assets: Vec<String>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub source_reviews: BTreeMap<String, crate::domain::SourceReview>,
}

/// A stable identifier connecting a built-in rule to the reviewed standards archive.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct StandardReference {
    pub source_id: String,
    pub controls: Vec<String>,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            schema_version: 1,
            architecture: None,
            suppressions: Vec::new(),
            exceptions: Vec::new(),
            constraints: Vec::new(),
            agent_obligations: Vec::new(),
            requires: Default::default(),
            exclude: Vec::new(),
            unstructured_documents: Default::default(),
            languages: Vec::new(),
            rulesets: vec!["core".into()],
            rules: BTreeMap::new(),
            categories: None,
            rule_categories: BTreeMap::new(),
            rule_lifecycle: BTreeMap::new(),
            checks: Vec::new(),
            profiles: BTreeMap::new(),
            custom_rules: None,
            verification_assets: Vec::new(),
            source_reviews: BTreeMap::new(),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(from = "RuleOverrides")]
pub struct RuleSetting {
    #[serde(default = "yes")]
    pub enabled: bool,
    #[serde(default = "yes")]
    pub required: bool,
    #[serde(default)]
    pub severity: Severity,
    #[serde(default)]
    pub parameters: BTreeMap<String, serde_json::Value>,
    #[serde(default)]
    pub source: Option<Source>,
    #[serde(default)]
    pub depends_on: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub provenance: Option<ProvenanceSpec>,
    #[serde(skip)]
    pub specified: std::collections::BTreeSet<String>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RuleOverrides {
    #[serde(default = "yes")]
    enabled: bool,
    required: Option<bool>,
    severity: Option<Severity>,
    #[serde(default)]
    parameters: BTreeMap<String, serde_json::Value>,
    source: Option<Source>,
    #[serde(default)]
    depends_on: Vec<String>,
    provenance: Option<ProvenanceSpec>,
}

impl From<RuleOverrides> for RuleSetting {
    fn from(value: RuleOverrides) -> Self {
        let mut specified = std::collections::BTreeSet::new();
        if value.required.is_some() {
            specified.insert("required".into());
        }
        if value.severity.is_some() {
            specified.insert("severity".into());
        }
        Self {
            enabled: value.enabled,
            required: value.required.unwrap_or(true),
            severity: value.severity.unwrap_or_default(),
            parameters: value.parameters,
            source: value.source,
            depends_on: value.depends_on,
            provenance: value.provenance,
            specified,
        }
    }
}

impl Default for RuleSetting {
    fn default() -> Self {
        Self {
            enabled: true,
            required: true,
            severity: Severity::Error,
            parameters: BTreeMap::new(),
            source: None,
            depends_on: Vec::new(),
            provenance: None,
            specified: Default::default(),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ProvenanceSpec {
    pub evidence_file: String,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Profile {
    pub include: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CommandCheck {
    pub id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub when_changed: Option<super::selection_contracts::WhenChanged>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub required_env: Vec<String>,
    #[serde(default)]
    pub kind: CheckKind,
    #[serde(default)]
    pub argv: Vec<String>,
    #[serde(default = "dot")]
    pub cwd: String,
    #[serde(default = "timeout")]
    pub timeout_seconds: u64,
    #[serde(default = "yes")]
    pub required: bool,
    #[serde(
        default,
        deserialize_with = "explicit_severity",
        skip_serializing_if = "Option::is_none"
    )]
    pub severity: Option<Severity>,
    #[serde(default)]
    pub depends_on: Vec<String>,
    #[serde(default)]
    pub reports: Vec<ReportSpec>,
    #[serde(default)]
    pub projects: Vec<ProjectSpec>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tool_facts: Option<crate::tool_evidence::contracts::OutputSpec>,
    #[serde(default)]
    pub expected_exit_code: i32,
    #[serde(default)]
    pub findings_exit_codes: Vec<i32>,
    #[serde(default)]
    pub tools: Vec<ToolVersion>,
    #[serde(default)]
    pub required_args: Vec<String>,
    #[serde(default)]
    pub evidence_file: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub compatibility: Option<crate::config::compatibility::CompatibilitySpec>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub test_effectiveness: Option<crate::config::test_effectiveness::TestEffectivenessSpec>,
}

impl CommandCheck {
    /// Files prepared for one producer execution; stdout paths are only labels.
    /// Baseline preparation uses its explicit path or the current-path fallback.
    pub fn file_outputs(&self, baseline: bool) -> impl Iterator<Item = &str> {
        self.reports
            .iter()
            .filter(|report| !report.from_stdout)
            .map(move |report| {
                if baseline {
                    report.baseline.as_deref().unwrap_or(&report.path)
                } else {
                    &report.path
                }
            })
            .chain(self.projects.iter().flat_map(|project| project.outputs()))
            .chain(
                self.tool_facts
                    .iter()
                    .filter(|output| !output.from_stdout)
                    .map(|output| output.path.as_str()),
            )
    }
}

/// Fresh Maven outputs from the same command, paths relative to the repository.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct MavenProject {
    pub root: String,
    pub effective_pom: String,
    pub dependency_tree: String,
    #[serde(default)]
    pub dependency_usage: bool,
}

/// Maven's original untagged form remains readable; new ecosystems identify themselves.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(untagged)]
pub enum ProjectSpec {
    Maven(MavenProject),
    Python(PythonProject),
}

impl ProjectSpec {
    pub fn root(&self) -> &str {
        match self {
            Self::Maven(project) => &project.root,
            Self::Python(project) => &project.root,
        }
    }
    pub fn outputs(&self) -> Vec<&str> {
        match self {
            Self::Maven(project) => vec![&project.effective_pom, &project.dependency_tree],
            Self::Python(project) => vec![&project.install_report],
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PythonProject {
    pub ecosystem: PythonEcosystem,
    pub root: String,
    pub source_root: String,
    pub test_source_root: String,
    pub install_report: String,
    pub install_target: String,
    #[serde(default)]
    pub extras: Vec<String>,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PythonEcosystem {
    Python,
}

#[derive(Debug, Clone, Copy, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum CheckKind {
    #[default]
    Command,
    Manual,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ToolVersion {
    pub id: String,
    pub argv: Vec<String>,
    #[serde(default)]
    pub inputs: Vec<String>,
    #[serde(default = "tool_timeout")]
    pub timeout_seconds: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ExpectedJUnitCase {
    pub classname: String,
    pub name: String,
}

fn explicit_expected_cases<'de, D: serde::Deserializer<'de>>(
    deserializer: D,
) -> Result<Vec<ExpectedJUnitCase>, D::Error> {
    let cases = Vec::<ExpectedJUnitCase>::deserialize(deserializer)?;
    if cases.is_empty() {
        return Err(serde::de::Error::custom(
            "expected_cases must be nonempty when declared",
        ));
    }
    Ok(cases)
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct InventorySpec {
    pub runner: InventoryRunner,
    pub tool_id: String,
    pub tool_version: String,
    pub paths: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub required_instances: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub minimum_instances: Option<usize>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name_pattern: Option<String>,
}

impl InventorySpec {
    pub fn names(&self) -> anyhow::Result<Option<regex::Regex>> {
        self.name_pattern
            .as_deref()
            .map(|pattern| {
                anyhow::ensure!(
                    !pattern.trim().is_empty() && pattern.len() <= 4096,
                    "Test inventory name_pattern must contain 1..4096 bytes"
                );
                Ok(regex::RegexBuilder::new(pattern)
                    .size_limit(1 << 20)
                    .build()?)
            })
            .transpose()
    }
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum InventoryRunner {
    GoogleTest,
    NodeTest,
    JunitJupiter,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ReportSpec {
    pub path: String,
    pub format: ReportFormat,
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "explicit_inventory"
    )]
    pub inventory: Option<InventorySpec>,
    #[serde(default)]
    pub from_stdout: bool,
    #[serde(default)]
    pub mode: IncrementMode,
    #[serde(default)]
    pub baseline: Option<String>,
    #[serde(default)]
    pub minimum_tests: Option<usize>,
    #[serde(
        default,
        skip_serializing_if = "Vec::is_empty",
        deserialize_with = "explicit_expected_cases"
    )]
    pub expected_cases: Vec<ExpectedJUnitCase>,
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "explicit_flaky_limit"
    )]
    pub maximum_flaky_tests: Option<usize>,
    #[serde(default)]
    pub minimum_coverage: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub target_coverage: Option<f64>,
    #[serde(default)]
    pub coverage_paths: Vec<String>,
    #[serde(default = "yes")]
    pub require_branch_coverage: bool,
}

fn explicit_inventory<'de, D: serde::Deserializer<'de>>(
    deserializer: D,
) -> Result<Option<InventorySpec>, D::Error> {
    InventorySpec::deserialize(deserializer).map(Some)
}

fn explicit_flaky_limit<'de, D: serde::Deserializer<'de>>(
    deserializer: D,
) -> Result<Option<usize>, D::Error> {
    usize::deserialize(deserializer).map(Some)
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum ReportFormat {
    CargoClippy,
    Javac,
    EslintJson,
    GolangciJson,
    RuffJson,
    PyrightJson,
    Junit,
    TestInventory,
    Checkstyle,
    Spotbugs,
    Pmd,
    PmdWithSuppressed,
    Sarif,
    Lcov,
    Cobertura,
    CoveragePy,
    Jacoco,
    Diagnostics,
}

#[derive(Debug, Clone, Copy, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum IncrementMode {
    #[default]
    Full,
    /// Keep all diagnostics emitted for the selected inputs, including
    /// unchanged callers. Explicit path feedback remains local.
    Project,
    ChangedLines,
    NewDiagnostics,
    Ratchet,
    AffectedScope,
}

impl IncrementMode {
    pub fn needs_baseline(self) -> bool {
        matches!(self, Self::NewDiagnostics | Self::Ratchet)
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TaskContract {
    pub schema_version: u32,
    pub task_id: String,
    pub acceptance: Vec<Acceptance>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Acceptance {
    pub id: String,
    pub description: String,
    pub verification: Verification,
    #[serde(default = "yes")]
    pub required: bool,
    #[serde(
        default,
        deserialize_with = "explicit_severity",
        skip_serializing_if = "Option::is_none"
    )]
    pub severity: Option<Severity>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Verification {
    pub check_id: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub required_env: Vec<String>,
    #[serde(default)]
    pub kind: CheckKind,
    #[serde(default)]
    pub argv: Vec<String>,
    #[serde(default = "dot")]
    pub cwd: String,
    #[serde(default = "timeout")]
    pub timeout_seconds: u64,
    #[serde(default)]
    pub depends_on: Vec<String>,
    #[serde(default)]
    pub required_args: Vec<String>,
    #[serde(default)]
    pub reports: Vec<ReportSpec>,
    #[serde(default)]
    pub projects: Vec<ProjectSpec>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tool_facts: Option<crate::tool_evidence::contracts::OutputSpec>,
    #[serde(default)]
    pub expected_exit_code: i32,
    #[serde(default)]
    pub findings_exit_codes: Vec<i32>,
    #[serde(default)]
    pub tools: Vec<ToolVersion>,
    #[serde(default)]
    pub evidence_file: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub compatibility: Option<crate::config::compatibility::CompatibilitySpec>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub test_effectiveness: Option<crate::config::test_effectiveness::TestEffectivenessSpec>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CustomRule {
    #[serde(default = "schema_one")]
    pub schema_version: u32,
    pub id: String,
    pub version: u32,
    pub source: Source,
    #[serde(default)]
    pub language: Vec<String>,
    #[serde(default = "yes")]
    pub required: bool,
    #[serde(default)]
    pub severity: Severity,
    #[serde(default)]
    pub applies_to: AppliesTo,
    #[serde(default)]
    pub requires_capabilities: Vec<String>,
    #[serde(default)]
    pub binding: Option<Binding>,
    pub when: Trigger,
    #[serde(default)]
    pub then: Assertions,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub expression: Option<crate::domain::operator_v3::Expr>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub assertion: Option<crate::rule_catalog::operator_v4::Expr>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub fact_sources: BTreeMap<String, crate::rule_catalog::operator_v4::FactSource>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub sources: BTreeMap<String, RuleSource>,
    pub fix: String,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AppliesTo {
    #[serde(default)]
    pub paths: Vec<String>,
    #[serde(default)]
    pub provenance_scope: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Trigger {
    pub entity: String,
    #[serde(default)]
    pub change: Option<String>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Assertions {
    #[serde(default)]
    pub require_marker: bool,
    #[serde(default)]
    pub require_dependency: Option<Dependency>,
    #[serde(default)]
    pub name_pattern: Option<String>,
    #[serde(default)]
    pub forbid_pattern: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub require_pattern: Option<String>,
    #[serde(default)]
    pub max_count: Option<usize>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub min_count: Option<usize>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max_lines: Option<usize>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max_total_words: Option<usize>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub required_paths: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Binding {
    pub marker: Marker,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Marker {
    #[serde(rename = "type")]
    pub kind: String,
    pub name: String,
    #[serde(default)]
    pub fields: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Dependency {
    #[serde(default)]
    pub group: Option<String>,
    pub artifact: String,
}

/// Explicit selector over facts supplied by existing adapters in one snapshot.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RuleSource {
    #[serde(default)]
    pub language: Vec<String>,
    pub when: Trigger,
    #[serde(default)]
    pub applies_to: AppliesTo,
    pub requires_capabilities: Vec<String>,
}
impl CustomRule {
    /// Compatibility projection for callers requesting a standalone V2 rule.
    /// Normal validation and evaluation borrow the selector directly.
    pub fn for_source(&self, source: &RuleSource) -> Self {
        Self {
            schema_version: 2,
            id: self.id.clone(),
            version: self.version,
            source: self.source.clone(),
            language: source.language.clone(),
            required: self.required,
            severity: self.severity,
            applies_to: source.applies_to.clone(),
            requires_capabilities: source.requires_capabilities.clone(),
            binding: None,
            when: source.when.clone(),
            then: Assertions::default(),
            expression: Some(crate::domain::operator_v3::Expr::Bool { value: true }),
            assertion: None,
            fact_sources: BTreeMap::new(),
            sources: BTreeMap::new(),
            fix: self.fix.clone(),
        }
    }
}
