//! Project rule semantics shared by the catalog and direct library evaluators.

use super::language::{SYNTAX_CAPABILITIES, SyntaxDeclarationError, require_syntax_capabilities};
use super::rule_validation::SemanticError;
use super::tool_source_validation::source_types;
use super::{operator, operator_v3, operator_v4};
use crate::config::{AppliesTo, Assertions, CustomRule, Marker, RuleSource, Trigger, constraints};
use anyhow::{Context, Result, bail, ensure};
use std::borrow::Cow;
use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

/// The V2 tree and the checks derived from it must always travel together.
#[derive(Debug)]
pub struct V2Program {
    expression: operator::Expr,
    checked: operator::Validated,
}

impl V2Program {
    fn compile(rule: &CustomRule, expression: &operator_v3::Expr) -> Result<Self> {
        let expression = operator::Expr::try_from(expression)?;
        let checked = expression.validate_fields(|field| syntax_field(rule, "entities", field))?;
        Ok(Self {
            expression,
            checked,
        })
    }

    pub fn parts(&self) -> (&operator::Expr, &operator::Validated) {
        (&self.expression, &self.checked)
    }
}

fn syntax_field(rule: &CustomRule, source: &str, field: operator::Field) -> Result<(), String> {
    let selector = if source == "entities" {
        &rule.when
    } else {
        &rule
            .sources
            .get(source)
            .ok_or_else(|| format!("Undeclared source: {source}"))?
            .when
    };
    if matches!(field, operator::Field::Path) && selector.entity == "commit" {
        return Err(format!(
            "Field path is unavailable for commit source {source}"
        ));
    }
    Ok(())
}

fn typed_field(rule: &CustomRule, source: &str, field: operator_v4::Field) -> Result<(), String> {
    use operator_v4::Field;
    if let Some(facts) = rule.fact_sources.get(source) {
        let absent = match field {
            Field::Target if facts.target.is_none() => "target",
            Field::Configuration if facts.configuration.is_none() => "configuration",
            _ => return Ok(()),
        };
        return Err(format!(
            "Field {absent} is unavailable without {absent} in fact source {source}"
        ));
    }
    if field == Field::Path {
        syntax_field(rule, source, operator::Field::Path)?;
    }
    Ok(())
}

/// The wire model has optional fields for compatibility. Execution requires
/// exactly the expression contract belonging to the selected schema.
#[derive(Debug)]
pub enum RuleBody {
    V1,
    V2(Arc<V2Program>),
    V3(operator_v3::Validated),
    V4(operator_v4::Validated),
}

impl RuleBody {
    pub fn from_definition(rule: &CustomRule) -> Result<Self> {
        let version = rule.schema_version;
        if matches!(version, 1..=3) && (rule.assertion.is_some() || !rule.fact_sources.is_empty()) {
            bail!("Typed tool facts and assertion require project-rule v4");
        }
        if matches!(version, 1 | 2) && !rule.sources.is_empty() {
            bail!("Named sources require project-rule v3");
        }
        match (version, &rule.expression) {
            (1, Some(_)) => bail!("Project-rule v1 cannot contain expression"),
            (1, None) => {
                ensure!(
                    rule.then != Assertions::default(),
                    "Custom rule must contain at least one assertion"
                );
                Ok(Self::V1)
            }
            (2 | 3, None) => bail!("Project-rule v2/v3 requires a typed expression"),
            (2, Some(expression)) => Ok(Self::V2(Arc::new(V2Program::compile(rule, expression)?))),
            (3, Some(expression)) => {
                let checked = expression
                    .validate_fields(rule.sources.keys(), |source, field| {
                        syntax_field(rule, source, field)
                    })?;
                Ok(Self::V3(checked))
            }
            (4, Some(_)) => bail!("Project-rule v4 uses assertion, not legacy expression"),
            (4, None) => {
                let assertion = rule
                    .assertion
                    .as_ref()
                    .context("Project-rule v4 requires assertion")?;
                let checked = assertion
                    .validate_fields(&source_types(rule)?, |source, field| {
                        typed_field(rule, source, field)
                    })?;
                Ok(Self::V4(checked))
            }
            _ => bail!("Unsupported custom rule schema_version: {version}"),
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Scope {
    Selected,
    FileAggregate,
    Named,
}

/// A source supplies a selector only. It never inherits the parent rule's
/// assertions, binding or feedback filter.
#[derive(Clone, Copy)]
pub struct Selector<'a> {
    pub language: &'a [String],
    pub applies_to: &'a AppliesTo,
    pub requires_capabilities: &'a [String],
    pub when: &'a Trigger,
    pub marker: Option<&'a Marker>,
    pub scope: Scope,
    implicit_files: bool,
    paths: Option<&'a globset::GlobSet>,
}

impl<'a> Selector<'a> {
    pub fn primary(rule: &'a CustomRule) -> Self {
        let aggregate = rule.when.entity == "file"
            && (rule.then.min_count.is_some()
                || rule.then.max_count.is_some()
                || rule.then.max_total_words.is_some());
        Self {
            paths: None,
            language: &rule.language,
            applies_to: &rule.applies_to,
            requires_capabilities: &rule.requires_capabilities,
            when: &rule.when,
            marker: rule.binding.as_ref().map(|binding| &binding.marker),
            // Legacy V1 library callers can inspect the supplied snapshot directly.
            implicit_files: rule.schema_version == 1
                && rule.when.entity == "file"
                && rule.requires_capabilities.is_empty(),
            scope: if aggregate {
                Scope::FileAggregate
            } else {
                Scope::Selected
            },
        }
    }

    pub fn named(source: &'a RuleSource) -> Self {
        Self {
            paths: None,
            language: &source.language,
            applies_to: &source.applies_to,
            requires_capabilities: &source.requires_capabilities,
            when: &source.when,
            marker: None,
            scope: Scope::Named,
            implicit_files: false,
        }
    }

    pub fn change(self) -> &'a str {
        self.when.change.as_deref().unwrap_or("added")
    }

    pub fn file_inventory(self) -> bool {
        self.when.entity == "file" && self.change() == "all"
    }

    pub fn requires(self, capability: &str) -> bool {
        self.requires_capabilities
            .iter()
            .any(|name| name == capability)
    }

    // Only an immutable, checked declaration can provide a compiled path set.
    pub fn validate(self) -> Result<()> {
        if self.paths.is_none() {
            self.validate_selection("")?;
            self.validate_languages().map_err(|(_, error)| error)?;
        }
        Ok(())
    }

    fn validate_selection(self, base: &str) -> Result<(), SemanticError> {
        let mut capabilities = BTreeSet::new();
        for (index, capability) in self.requires_capabilities.iter().enumerate() {
            let supported = SYNTAX_CAPABILITIES.contains(&capability.as_str())
                || matches!(
                    capability.as_str(),
                    "files" | "commits" | "dependency_resolution" | "external_provenance"
                );
            if !supported || !capabilities.insert(capability.as_str()) {
                return Err(SemanticError::new(
                    format!("{base}/requires_capabilities/{index}"),
                    format!("Unknown or duplicate capability: {capability}"),
                ));
            }
        }
        let entity = self.when.entity.as_str();
        let required = match entity {
            "test_method" => "test_methods",
            "comment" => "comments",
            "import" => "imports",
            "file" => "files",
            "commit" => "commits",
            other => {
                return Err(SemanticError::new(
                    format!("{base}/when/entity"),
                    format!("Unsupported custom rule entity: {other}"),
                ));
            }
        };
        if !capabilities.contains(required) && !self.implicit_files {
            return Err(SemanticError::new(
                format!("{base}/requires_capabilities"),
                format!("Custom rule must declare capability {required}"),
            ));
        }
        let change = self.change();
        if !matches!(change, "added" | "modified" | "renamed" | "any" | "all")
            || change == "all" && entity != "file"
            || entity == "commit" && change != "added"
            || matches!(entity, "comment" | "import") && !matches!(change, "added" | "any")
        {
            return Err(SemanticError::new(
                format!("{base}/when/change"),
                format!("Unsupported change {change} for {entity}"),
            ));
        }
        if entity == "commit" && (!self.language.is_empty() || !self.applies_to.paths.is_empty()) {
            let key = if self.language.is_empty() {
                "applies_to/paths"
            } else {
                "language"
            };
            return Err(SemanticError::new(
                format!("{base}/{key}"),
                "Commit rules cannot use file language or path filters",
            ));
        }
        if self.scope == Scope::Named && self.applies_to.provenance_scope.is_some() {
            return Err(SemanticError::new(
                format!("{base}/applies_to/provenance_scope"),
                "Marker binding and provenance_scope require a marker assertion",
            ));
        }
        Ok(())
    }

    fn validate_languages(self) -> Result<(), (usize, SyntaxDeclarationError)> {
        for (index, language) in self.language.iter().enumerate() {
            require_syntax_capabilities(language, self.requires_capabilities)
                .map_err(|error| (index, error))?;
        }
        Ok(())
    }

    fn validate_declaration(self, base: &str) -> Result<globset::GlobSet> {
        // Catalog declarations always need explicit capabilities, including V1.
        Self {
            implicit_files: false,
            ..self
        }
        .validate_selection(base)?;
        self.validate_languages().map_err(|(index, error)| {
            let issue = SemanticError::new(format!("{base}/language/{index}"), &error);
            anyhow::Error::new(error).context(issue)
        })?;
        self.compile_paths(base)
    }

    fn compile_paths(self, base: &str) -> Result<globset::GlobSet> {
        let mut paths = globset::GlobSetBuilder::new();
        for (index, path) in self.applies_to.paths.iter().enumerate() {
            paths.add(globset::Glob::new(path).map_err(|error| {
                SemanticError::new(format!("{base}/applies_to/paths/{index}"), error)
            })?);
        }
        paths
            .build()
            .map_err(|error| SemanticError::new(format!("{base}/applies_to/paths"), error).into())
    }

    pub fn paths(self) -> Result<Cow<'a, globset::GlobSet>> {
        match self.paths {
            Some(checked) => Ok(Cow::Borrowed(checked)),
            None => Ok(Cow::Owned(self.compile_paths("")?)),
        }
    }
}

pub enum FileCheck {
    Declaration,
    Selected(usize),
}

/// Catalog declarations require an inventory for all three assertions. A direct
/// V1 file delta with no surviving files has no per-file line limit to apply.
/// Aggregate totals and required paths always need the complete inventory.
pub fn validate_file_assertions(rule: &CustomRule, check: FileCheck) -> Result<(), SemanticError> {
    let empty_v1_files = matches!(check, FileCheck::Selected(0))
        && rule.schema_version == 1
        && rule.when.entity == "file";
    let per_file = rule.then.max_lines.is_some() && !empty_v1_files;
    let aggregate = rule.then.max_total_words.is_some() || !rule.then.required_paths.is_empty();
    if (per_file || aggregate) && !Selector::primary(rule).file_inventory() {
        let field = if per_file {
            "max_lines"
        } else if rule.then.max_total_words.is_some() {
            "max_total_words"
        } else {
            "required_paths"
        };
        return Err(SemanticError::new(
            format!("/then/{field}"),
            "File inventory assertions require file entities with change: all",
        ));
    }
    if let (Some(minimum), Some(maximum)) = (rule.then.min_count, rule.then.max_count)
        && minimum > maximum
    {
        return Err(SemanticError::new(
            "/then/min_count",
            "min_count exceeds max_count",
        ));
    }
    validate_required_paths(&rule.then.required_paths)
}

fn validate_required_paths(paths: &[String]) -> Result<(), SemanticError> {
    if paths.len() > 256 {
        return Err(SemanticError::new(
            "/then/required_paths",
            "required_paths exceeds 256 files",
        ));
    }
    let mut unique = BTreeSet::new();
    for (index, path) in paths.iter().enumerate() {
        let pointer = || format!("/then/required_paths/{index}");
        let normalized = crate::paths::relative(std::path::Path::new(path))
            .map_err(|error| SemanticError::new(pointer(), error))?;
        if normalized.is_empty()
            || normalized != *path
            || path.contains(['*', '?', '[', ']', '{', '}'])
            || !unique.insert(path)
        {
            return Err(SemanticError::new(
                pointer(),
                "required_paths must contain unique normalized literal file paths",
            ));
        }
    }
    Ok(())
}

/// Immutable state shared within a single policy load. The original declaration
/// stays in the catalog, including the V3/V4 expression trees.
#[derive(Debug)]
pub(crate) struct RuleProgram {
    id: String,
    revision: u32,
    pub(crate) body: RuleBody,
    primary: globset::GlobSet,
    sources: BTreeMap<String, globset::GlobSet>,
    pub(crate) patterns: SubjectPatterns,
}

impl RuleProgram {
    pub(crate) fn primary<'a>(&'a self, rule: &'a CustomRule) -> Selector<'a> {
        Selector {
            paths: Some(&self.primary),
            ..Selector::primary(rule)
        }
    }
    pub(crate) fn named<'a>(&'a self, rule: &'a CustomRule, name: &str) -> Result<Selector<'a>> {
        let source = rule.sources.get(name).context("Unknown named selector")?;
        let paths = self
            .sources
            .get(name)
            .with_context(|| format!("Missing compiled paths for source {name}"))?;
        Ok(Selector {
            paths: Some(paths),
            ..Selector::named(source)
        })
    }

    pub(crate) fn matches(&self, rule: &CustomRule) -> bool {
        self.id == rule.id
            && self.revision == rule.version
            && matches!(
                (rule.schema_version, &self.body),
                (1, RuleBody::V1)
                    | (2, RuleBody::V2(_))
                    | (3, RuleBody::V3(_))
                    | (4, RuleBody::V4(_))
            )
    }
}

#[derive(Debug)]
pub struct SubjectPatterns {
    pub name: Option<regex::Regex>,
    pub forbid: Option<regex::Regex>,
    pub require: Option<regex::Regex>,
}

impl SubjectPatterns {
    pub fn compile(assertions: &Assertions) -> Result<Self> {
        let compile = |pattern: &Option<String>, field: &str| {
            pattern
                .as_deref()
                .map(regex::Regex::new)
                .transpose()
                .map_err(|error| SemanticError::new(format!("/then/{field}"), error))
        };
        Ok(Self {
            name: compile(&assertions.name_pattern, "name_pattern")?,
            forbid: compile(&assertions.forbid_pattern, "forbid_pattern")?,
            require: compile(&assertions.require_pattern, "require_pattern")?,
        })
    }
}

pub(crate) fn validate(rule: &CustomRule) -> Result<RuleProgram> {
    constraints::id(&rule.id)?;
    let body = RuleBody::from_definition(rule)?;
    let mut sources = BTreeMap::new();
    for (name, source) in &rule.sources {
        let paths = Selector::named(source).validate_declaration(&format!("/sources/{name}"))?;
        sources.insert(name.clone(), paths);
    }
    if rule.version == 0 {
        bail!("Custom rule version must be positive");
    }
    constraints::source(&rule.source)?;
    if rule.fix.trim().is_empty() {
        bail!("Custom rule needs actionable fix text");
    }
    let selector = Selector::primary(rule);
    let primary = selector.validate_declaration("")?;
    validate_file_assertions(rule, FileCheck::Declaration)?;
    let patterns = SubjectPatterns::compile(&rule.then)?;
    if required_marker(rule)?.is_none()
        && (rule.binding.is_some() || rule.applies_to.provenance_scope.is_some())
    {
        bail!("Marker binding and provenance_scope require a marker assertion");
    }
    if let Some(dependency) = &rule.then.require_dependency
        && (rule.when.entity != "test_method"
            || dependency.artifact.trim().is_empty()
            || !selector.requires("dependency_resolution"))
    {
        bail!("Dependency assertions need test_method, artifact and dependency_resolution");
    }
    Ok(RuleProgram {
        id: rule.id.clone(),
        revision: rule.version,
        body,
        patterns,
        primary,
        sources,
    })
}

pub fn required_marker(rule: &CustomRule) -> Result<Option<&Marker>> {
    if !rule.then.require_marker {
        return Ok(None);
    }
    if rule.when.entity != "test_method" {
        bail!("Marker assertions require test_method entities");
    }
    let marker = &rule
        .binding
        .as_ref()
        .context("require_marker requires an explicit binding")?
        .marker;
    let capability = match marker.kind.as_str() {
        "annotation" => "annotations",
        "comment" => "comments",
        "git_trailer" => "commits",
        other => bail!("Unsupported marker binding: {other}"),
    };
    if !Selector::primary(rule).requires(capability) {
        bail!("Marker binding requires declared capability {capability}");
    }
    if marker.name.trim().is_empty()
        || marker
            .fields
            .iter()
            .any(|field| constraints::id(field).is_err())
    {
        bail!("Marker name and field identifiers must be nonempty and valid");
    }
    match rule.applies_to.provenance_scope.as_deref() {
        Some("all_added_tests" | "ai_only") => {}
        Some(scope) => bail!("Unsupported provenance_scope: {scope}"),
        None => bail!("Marker assertion needs explicit provenance_scope"),
    }
    Ok(Some(marker))
}

#[cfg(test)]
mod scenario_tests {
    use super::*;
    use serde_json::json;
    fn rule() -> CustomRule {
        serde_json::from_value(json!({"id":"meaningful-tests","version":1,"source":{"document":"AGENTS.md","section":"Tests","content_hash":format!("sha256:{}","0".repeat(64))},"language":["python"],"requires_capabilities":["test_methods","comments"],"when":{"entity":"test_method"},"then":{"min_count":1},"fix":"Add a scenario test"})).unwrap()
    }

    #[test]
    fn validates_each_explicit_language_against_its_syntax_capabilities() {
        use crate::domain::language::{LANGUAGES, SyntaxDeclarationError};

        let mut candidate = rule();
        candidate.when.entity = "import".into();
        candidate.requires_capabilities = vec!["imports".into()];
        candidate.language = vec!["java".into(), "go".into()];
        validate(&candidate).unwrap();

        candidate.language.push("shell".into());
        let error = validate(&candidate).unwrap_err();
        assert!(matches!(
            error.downcast_ref::<SyntaxDeclarationError>(),
            Some(SyntaxDeclarationError::UnsupportedCapability { language: "shell", capability })
                if capability == "imports"
        ));

        candidate.language[2] = "kotlin".into();
        let error = validate(&candidate).unwrap_err();
        assert!(matches!(
            error.downcast_ref::<SyntaxDeclarationError>(),
            Some(SyntaxDeclarationError::UnknownLanguage { language }) if language == "kotlin"
        ));
        let message = error.to_string();
        assert!(message.contains("no syntax adapter"));
        assert!(
            LANGUAGES
                .iter()
                .all(|language| message.contains(language.name))
        );

        candidate.language.clear();
        validate(&candidate).unwrap();

        candidate.when.entity = "test_method".into();
        candidate.language = vec!["rust".into()];
        candidate.requires_capabilities = vec![
            "test_methods".into(),
            "annotations".into(),
            "dependency_resolution".into(),
        ];
        validate(&candidate).unwrap();
    }

    #[test]
    fn schema_generation_and_marker_scope_cannot_silently_change_assertion_semantics() {
        let expression = json!({"op":"compare","left":{"op":"count","input":{"op":"entities"}},"relation":"ge","right":{"op":"number","value":1}});
        for (case, message) in [
            (0, "Unsupported custom rule schema"),
            (1, "v1 cannot"),
            (2, "requires a typed expression"),
            (3, "Named sources require"),
            (4, "Commit rules cannot"),
            (5, "test_method entities"),
            (6, "explicit provenance_scope"),
            (7, "require a marker assertion"),
        ] {
            let mut candidate = rule();
            match case {
                0=>candidate.schema_version=99,
                1=>candidate.expression=Some(serde_json::from_value(expression.clone()).unwrap()),
                2=>candidate.schema_version=2,
                3=>candidate.sources=serde_json::from_value(json!({"tests":{"when":{"entity":"file","change":"all"},"requires_capabilities":["files"]}})).unwrap(),
                4=>{candidate.when.entity="commit".into();candidate.requires_capabilities.push("commits".into());},
                5=>{candidate.when.entity="comment".into();candidate.then.require_marker=true;},
                6=>{candidate.then.require_marker=true;candidate.binding=Some(serde_json::from_value(json!({"marker":{"type":"comment","name":"Generated","fields":[]}})).unwrap());},
                _=>candidate.applies_to.provenance_scope=Some("all_added_tests".into()),
            }
            assert!(
                validate(&candidate)
                    .unwrap_err()
                    .to_string()
                    .contains(message),
                "{case}"
            );
        }
        for version in [2, 3] {
            let mut candidate = rule();
            candidate.schema_version = version;
            candidate.expression = Some(serde_json::from_value(expression.clone()).unwrap());
            if version == 3 {
                candidate.sources=serde_json::from_value(json!({"tests":{"when":{"entity":"file","change":"all"},"requires_capabilities":["files"]}})).unwrap();
            }
            validate(&candidate).unwrap();
            let bytes = serde_json::to_vec(&candidate).unwrap();
            let (actual, parsed, issues) =
                crate::config::rule_schema::inspect_versioned(&bytes).unwrap();
            assert_eq!(actual, version);
            assert!(issues.is_empty(), "{issues:?}");
            assert_eq!(parsed.unwrap().id, candidate.id);
        }
    }
}
