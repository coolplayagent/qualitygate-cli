//! GoogleTest --gtest_list_tests --gtest_output=json:... is discovery only.
//! An execution report contains additional fields and must not enter this path.
use super::test_inventory::{Inventory, Key, validate_text};
use crate::source_analysis::syntax::runner_declarations::{Form, Macro};
use anyhow::{Result, bail, ensure};
use serde::Deserialize;
use std::collections::BTreeSet;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct List {
    tests: usize,
    name: String,
    testsuites: Vec<Suite>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Suite {
    name: String,
    tests: usize,
    testsuite: Vec<Case>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Case {
    name: String,
    file: String,
    line: usize,
    #[serde(default, deserialize_with = "parameter")]
    value_param: Option<String>,
    #[serde(default, deserialize_with = "parameter")]
    type_param: Option<String>,
}

fn parameter<'de, D: serde::Deserializer<'de>>(de: D) -> Result<Option<String>, D::Error> {
    String::deserialize(de).map(Some)
}

pub(super) fn parse(text: &str, inventory: &mut Inventory<'_>) -> Result<()> {
    let list: List = serde_json::from_str(text)?;
    ensure!(
        list.name == "AllTests" && list.tests <= 50_000,
        "Invalid GoogleTest inventory root"
    );
    let mut suites = BTreeSet::new();
    let mut total = 0;
    for suite in list.testsuites {
        validate_text(&suite.name, "GoogleTest suite")?;
        ensure!(
            suite.tests == suite.testsuite.len() && suites.insert(suite.name.clone()),
            "Duplicate GoogleTest suite or contradictory test count"
        );
        let parts: Vec<_> = suite.name.split('/').collect();
        ensure!(
            parts.iter().all(|s| identifier(s)),
            "Invalid GoogleTest suite components"
        );
        // All methods in a given typed suite share the same type, even
        // when the type is represented by a custom suffix.
        let suite_type = suite
            .testsuite
            .first()
            .and_then(|case| case.type_param.as_deref());
        if let Some(ty) = suite_type {
            validate_text(ty, "GoogleTest type parameter")?;
        }
        for case in &suite.testsuite {
            ensure!(
                case.type_param.as_deref() == suite_type,
                "GoogleTest suite contains contradictory type parameters"
            );
            total += 1;
            validate_text(&case.name, "GoogleTest case")?;
            let names: Vec<_> = case.name.split('/').collect();
            ensure!(
                names.iter().all(|s| identifier(s)),
                "Invalid GoogleTest case components"
            );
            let (class, method, kind) = match (
                parts.as_slice(),
                names.as_slice(),
                case.type_param.is_some(),
                case.value_param.is_some(),
            ) {
                ([class], [method], false, false) => (class, method, Macro::Ordinary),
                ([class] | [_, class], [method, _], false, true) => (class, method, Macro::Value),
                ([class, _], [method], true, false) => (class, method, Macro::Typed),
                ([_, class, _], [method], true, false) => (class, method, Macro::TypedPattern),
                _ => bail!("GoogleTest parameter evidence contradicts the instance identity"),
            };
            let key = Key::Google(
                inventory.file(&case.file)?,
                case.line,
                format!("{class}.{method}"),
            );
            let form = &inventory.lookup(&key)?.site.form;
            ensure!(
                *form == Form::Google(kind)
                    || (kind == Macro::Typed && *form == Form::Google(Macro::TypedPattern)),
                "GoogleTest instance does not match its declaration kind"
            );
            let id = format!("{}.{}", suite.name, case.name);
            inventory.observe(&key, id.clone(), id, "listed")?;
        }
    }
    ensure!(
        list.tests == total,
        "Contradictory GoogleTest inventory total"
    );
    Ok(())
}

fn identifier(value: &str) -> bool {
    !value.is_empty()
        && value
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'_')
}
