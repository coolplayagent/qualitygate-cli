//! Check planning entry points.

use crate::config::*;

use anyhow::{Context, Result, bail};
use std::path::Path;

pub const CONFIG_FILE: &str = "qualitygate.yaml";
pub const MAX_CONFIG_BYTES: usize = 1_048_576;

/// Validate mapping uniqueness before deserializing typed maps, whose visitors
/// would otherwise accept a later value for the same YAML key.
pub(crate) fn parse_yaml<T: serde::de::DeserializeOwned>(bytes: &[u8]) -> Result<T> {
    let _: serde_norway::Value = yaml_budget::value(bytes)?;
    Ok(serde_norway::from_slice(bytes)?)
}

fn declaration(bytes: &[u8]) -> Result<Config> {
    if bytes.len() > MAX_CONFIG_BYTES {
        bail!("Configuration exceeds {MAX_CONFIG_BYTES} bytes");
    }
    runtime::requirements(bytes)?;
    let config = runtime::policy(bytes).context("Invalid qualitygate YAML")?;
    validation::layout(&config, false)?;
    Ok(config)
}

fn resolve_builtins(config: &Config) -> Result<Option<(Config, catalog::Catalog)>> {
    if config.custom_rules.is_some() {
        return Ok(None);
    }
    let catalog = catalog::Catalog::builtins(config)?;
    Ok(Some((catalog.resolve(config)?, catalog)))
}

/// Preserve the declared settings for callers that edit or archive the policy.
pub fn parse(bytes: &[u8]) -> Result<Config> {
    let config = declaration(bytes)?;
    resolve_builtins(&config)?;
    Ok(config)
}

/// Bootstrap can resolve a built-in policy immediately. Project declarations
/// require a separate bounded read of the selected custom rule directory.
pub fn parse_for_capture(bytes: &[u8]) -> Result<(Config, Option<catalog::Catalog>)> {
    let config = declaration(bytes)?;
    Ok(match resolve_builtins(&config)? {
        Some((effective, catalog)) => (effective, Some(catalog)),
        None => (config, None),
    })
}

/// Resolve the selected policy against one freshly loaded, executable catalog.
/// The bootstrap's parsed assets never cross the snapshot boundary.
pub fn parse_for_execution<'a>(
    bytes: &[u8],
    files: impl IntoIterator<Item = (&'a str, &'a [u8])>,
) -> Result<(Config, ExecutionCatalog)> {
    let config = declaration(bytes)?;
    let catalog = ExecutionCatalog::load(&config, files)?;
    Ok((catalog.resolve(&config)?, catalog))
}

pub fn read(root: &Path, file: &Path) -> Result<Config> {
    use std::io::Read;

    let file = crate::paths::confined(root, file)?;
    let metadata = std::fs::metadata(&file).map_err(|error| read_error(&file, error))?;
    validate_file_metadata(&file, &metadata)?;
    let input = std::fs::File::open(&file).map_err(|error| read_error(&file, error))?;
    validate_file_metadata(
        &file,
        &input.metadata().map_err(|error| read_error(&file, error))?,
    )?;
    let mut bytes = Vec::new();
    input
        .take(MAX_CONFIG_BYTES as u64 + 1)
        .read_to_end(&mut bytes)
        .map_err(|error| read_error(&file, error))?;
    parse(&bytes)
}

pub(crate) fn validate_file_metadata(file: &Path, metadata: &std::fs::Metadata) -> Result<()> {
    if !metadata.is_file() {
        bail!(
            "Cannot read {}: configuration must be a regular file",
            crate::paths::display(file)
        );
    }
    if metadata.len() > MAX_CONFIG_BYTES as u64 {
        bail!("Configuration exceeds {MAX_CONFIG_BYTES} bytes");
    }
    Ok(())
}

pub(crate) fn read_error(file: &Path, error: std::io::Error) -> anyhow::Error {
    if error.kind() == std::io::ErrorKind::NotFound {
        crate::domain::PolicyInputError::LocalConfigurationMissing {
            path: crate::paths::display(file).to_string(),
        }
        .into()
    } else {
        anyhow::Error::new(error).context(format!("Cannot read {}", crate::paths::display(file)))
    }
}

/// Initializes a candidate policy without overwriting any existing configuration.
pub fn init(root: &Path) -> Result<Config> {
    init_at(root, Path::new(CONFIG_FILE))
}

pub fn init_at(root: &Path, configuration: &Path) -> Result<Config> {
    Ok(initialize_at(root, configuration, false)?.config)
}

/// Enables a candidate rule without changing the policy trust decision.
pub fn enable_rule(root: &Path, path: &Path, rule_id: &str) -> Result<()> {
    rule_management::update(
        root,
        path,
        rule_management::Mutation::Enable(rule_id.into()),
    )?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::domain::Severity;

    #[test]
    fn capture_and_execution_resolve_fresh_catalogs_and_preserve_declarations() {
        let bytes = b"schema_version: 1\nrules: {diff-size: {parameters: {max_added_lines: 4}}}\n";
        let declared = parse(bytes).unwrap();
        assert_eq!(declared.rules["diff-size"].severity, Severity::Error);
        let (effective, catalog) = parse_for_capture(bytes).unwrap();
        assert_eq!(effective.rules["diff-size"].severity, Severity::Warning);
        let mut catalog = catalog.unwrap();
        catalog.entries.clear();
        let (loaded, execution) = parse_for_execution(bytes, []).unwrap();
        assert!(execution.entry("diff-size").is_ok());
        assert_eq!(
            serde_json::to_value(effective).unwrap(),
            serde_json::to_value(loaded).unwrap()
        );
        let edited = b"schema_version: 1\nrules: {diff-size: {severity: error}}\n";
        let (loaded, _) = parse_for_execution(edited, []).unwrap();
        assert_eq!(loaded.rules["diff-size"].severity, Severity::Error);
        let project = b"schema_version: 1\ncustom_rules: local\nrules: {local: {}}\n";
        assert!(parse_for_capture(project).unwrap().1.is_none());
        assert!(parse_for_execution(project, []).is_err());
        assert!(parse_for_execution(project, [("local/rule.yaml", b"[".as_slice())]).is_err());
    }

    #[test]
    fn all_policy_entry_points_reject_invalid_layout_and_unresolvable_builtins() {
        for bytes in [
            b"schema_version: 1\nschema_version: 1\n".as_slice(),
            b"schema_version: 1\nunknown: true\n",
            b"schema_version: 1\nrules: {unknown: {}}\n",
            b"schema_version: 1\nrules: {diff-size: {parameters: {max_added_lines: 0}}}\n",
        ] {
            let expected = parse(bytes).unwrap_err().to_string();
            let capture = parse_for_capture(bytes).unwrap_err();
            let execution = parse_for_execution(bytes, []).err().unwrap();
            assert_eq!(capture.to_string(), expected);
            assert_eq!(execution.to_string(), expected);
        }
    }
}
