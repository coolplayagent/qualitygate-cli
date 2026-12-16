//! Added files use syntax irrespective of line diffs. Every selected file is
//! checked in the existing bounded batch and contributes one file to the scope.
use crate::{
    adapters::{
        diagnostic_budget::BuiltinResult,
        syntax::{
            self,
            python_calls::{self, Target},
            review::{self, View},
            sleep_calls,
        },
    },
    domain::{Diagnostic, Range},
    report_evidence::report::diagnostic,
};
use anyhow::{Result, ensure};
use std::{
    collections::BTreeSet,
    time::{Duration, Instant},
};

pub(crate) fn inspect(
    result: &BuiltinResult,
    path: &str,
    source: &str,
    language: &'static str,
    fix: &str,
    cache: Option<&syntax::Cache>,
) -> Result<Vec<Diagnostic>> {
    let deadline = result
        .deadline()
        .min(Instant::now() + Duration::from_secs(2));
    let bytes = source.as_bytes();
    let language = if path.ends_with(".h") {
        "cpp"
    } else {
        language
    };
    let parse = || {
        syntax::review_tree(cache, path, language, bytes, deadline, || {
            review::parse(bytes, language, path, deadline)
        })
    };
    let id = result.id.as_str();
    let mut found = Vec::new();
    // Keep the public added-file assertion ID. The analysis and node kind
    // identify the detector without claiming a line regex was applied.
    let mut emit = |kind: &str, lines: Range, span: std::ops::Range<usize>| {
        ensure!(
            Instant::now() < deadline,
            "Added-file syntax review exceeded its deadline"
        );
        let evidence = serde_json::json!({
            "analysis": "syntax",
            "assertion": "forbid_pattern",
            "node_kind": kind,
            "language": language,
            "resolution": "file-local syntax and bindings"
        });
        let finding = diagnostic(
            id,
            Some(path),
            Some(lines),
            format!("Added file contains syntax selected by {id}"),
            evidence,
            fix,
            &format!("{path}:{}:{}:{kind}", span.start, span.end),
        );
        result.push_buffered(&mut found, finding)
    };
    let target = match (id, language) {
        ("no-os-path", "python") => Some(Target::PathOperation),
        ("no-print", "python") => Some(Target::Print),
        ("no-test-sleep", "python") => Some(Target::Sleep),
        _ => None,
    };
    if let Some(target) = target {
        let sites = syntax::cached_python_calls(cache, path, bytes, deadline, || {
            let parsed = parse()?;
            let view = View::for_kinds(
                &parsed.tree,
                bytes,
                &BTreeSet::new(),
                deadline,
                0,
                python_calls::KINDS,
            )?;
            python_calls::resolve(&view)
        })?;
        for site in sites.iter().filter(|site| site.target == target) {
            emit("call", site.lines.clone(), site.bytes.clone())?;
        }
        return Ok(found);
    }
    let parsed = parse()?;
    let kinds: &[&str] = match (id, language) {
        ("no-bare-except", "python") => &["except_clause"],
        ("no-test-sleep", _) => sleep_calls::kinds(language)?,
        _ => anyhow::bail!("No added-file syntax check for {id} in {path}"),
    };
    let view = View::for_kinds(&parsed.tree, bytes, &BTreeSet::new(), deadline, 0, kinds)?;
    let sleep = (id == "no-test-sleep")
        .then(|| sleep_calls::Calls::new(language, &view))
        .transpose()?;
    for &node in &view.nodes {
        view.charge()?;
        let end = if let Some(calls) = &sleep {
            if !calls.matches(&view, node)? {
                continue;
            }
            node
        } else {
            ensure!(
                id == "no-bare-except",
                "Missing added-file binding evidence"
            );
            let Some(colon) = python_calls::bare_header(&view, node)? else {
                continue;
            };
            colon
        };
        emit(
            node.kind(),
            Range {
                start_line: node.start_position().row + 1,
                end_line: end.end_position().row + usize::from(end.end_position().column != 0),
            },
            node.start_byte()..end.end_byte(),
        )?;
    }
    Ok(found)
}
