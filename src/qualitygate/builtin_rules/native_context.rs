//! Select C-family syntax once per snapshot and apply each rule's own settings.
use crate::{
    adapters::{
        diagnostic_budget::BuiltinResult,
        parallel,
        syntax::{self, review},
    },
    config::RuleSetting,
    domain::{Diagnostic, rule_guidance, rule_parameters::review_identifiers},
    snapshot::{Change, Snapshot},
    source_analysis::{
        native_flow, native_macros, native_records,
        native_sites::{Observation, Signal, Site},
        native_test_state,
    },
};
use anyhow::{Context, Result, ensure};
use globset::{Glob, GlobSetBuilder};
use std::{
    collections::BTreeSet,
    sync::Arc,
    time::{Duration, Instant},
};

struct Source<'a> {
    path: &'a str,
    language: &'static str,
    bytes: &'a [u8],
    change: &'a Change,
    previous: Option<(&'a str, &'a [u8])>,
}

struct Selection<'a> {
    signal: Signal,
    names: BTreeSet<&'a str>,
    guidance: Option<&'a rule_guidance::Diagnostic>,
    cache: Option<&'a syntax::Cache>,
}

pub(crate) fn evaluate(
    result: &mut BuiltinResult,
    setting: &RuleSetting,
    snapshot: &Snapshot,
    cache: Option<&syntax::Cache>,
    guidance: Option<&rule_guidance::Diagnostic>,
) -> Result<()> {
    let signal = Signal::for_id(&result.id)?;
    let cpp_only = signal == Signal::TestState;
    let languages: &[&str] = if cpp_only { &["cpp"] } else { &["c", "cpp"] };
    ensure!(
        setting.parameters.get("languages") == Some(&serde_json::json!(languages)),
        "{} requires languages: {languages:?}",
        result.id
    );
    let key = match signal {
        Signal::Layout => Some("shared_structs"),
        Signal::Protocol => Some("protocol_fields"),
        _ => None,
    };
    let names = match key {
        Some(key) => review_identifiers(
            key,
            setting
                .parameters
                .get(key)
                .with_context(|| format!("{} requires {key}", result.id))?,
        )?,
        None => BTreeSet::new(),
    };
    let selection = Selection {
        signal,
        names,
        guidance,
        cache,
    };
    let mut filter = GlobSetBuilder::new();
    if let Some(paths) = setting.parameters.get("paths") {
        for pattern in paths.as_array().context("Expected path globs")? {
            filter.add(Glob::new(pattern.as_str().context("Expected path glob")?)?);
        }
    }
    let filter = filter.build()?;
    let mut sources = Vec::new();
    for (path, change) in &snapshot.changes {
        result.check_deadline()?;
        if change.kind == "deleted"
            || (change.added_lines.is_empty() && signal != Signal::Layout)
            || !snapshot.includes(path)
            || (!filter.is_empty() && !filter.is_match(path))
        {
            continue;
        }
        let language = match path.rsplit_once('.') {
            Some((_, "c")) if !cpp_only => "c",
            Some((_, "h" | "cc" | "cpp" | "cxx" | "hh" | "hpp" | "hxx")) => "cpp",
            _ => continue,
        };
        let file = change
            .current_file(path, &snapshot.files)?
            .context("Missing current native file")?;
        let previous = if signal == Signal::Layout {
            change
                .previous_file(path, &snapshot.base_files)?
                .map(|(p, f)| (p, f.bytes.as_slice()))
        } else {
            None
        };
        sources.push(Source {
            path,
            language,
            bytes: &file.bytes,
            change,
            previous,
        });
    }
    let batches = parallel::map_sources(
        &sources,
        result.deadline(),
        |s| s.bytes.len() + s.previous.map_or(0, |(_, b)| b.len()),
        |source| {
            selection
                .inspect(result, source)
                .map_err(|e| anyhow::anyhow!("C/C++ review incomplete for {}: {e:#}", source.path))
        },
    )?;
    for batch in batches {
        result.matched_entities += batch.len();
        result.diagnostics.extend(batch);
    }
    result
        .metadata
        .insert("analysis".into(), serde_json::json!("language-syntax"));
    Ok(())
}

impl Selection<'_> {
    fn inspect(&self, result: &BuiltinResult, source: &Source<'_>) -> Result<Vec<Diagnostic>> {
        let Source {
            path,
            language,
            bytes,
            change,
            previous,
        } = *source;
        let deadline = result
            .deadline()
            .min(Instant::now() + Duration::from_secs(2));
        let lines = &change.added_lines;
        let parse = |path: &str, bytes: &[u8]| {
            syntax::review_tree(self.cache, path, language, bytes, deadline, || {
                review::parse(bytes, language, path, deadline)
            })
        };
        let sites: Arc<[Site]> = match self.signal {
            Signal::Layout => {
                let current = parse(path, bytes)?;
                if let Some((old_path, old)) = previous {
                    let baseline = parse(old_path, old)?;
                    native_records::compare(
                        (&baseline.tree, old),
                        (&current.tree, bytes),
                        &self.names,
                        deadline,
                    )?
                    .into()
                } else {
                    Arc::from([])
                }
            }
            Signal::Macro => {
                native_macros::scan(&parse(path, bytes)?.tree, bytes, lines, language, deadline)?
                    .into()
            }
            Signal::TestState => {
                native_test_state::scan(&parse(path, bytes)?.tree, bytes, lines, deadline)?.into()
            }
            _ => syntax::context_sites(self.cache, path, language, bytes, lines, deadline, || {
                native_flow::collect(&parse(path, bytes)?.tree, bytes, lines, deadline)
            })?,
        };
        let mut batch = Vec::new();
        for site in sites.iter().filter(|site| site.signal == self.signal) {
            ensure!(Instant::now() < deadline, "C/C++ review deadline exceeded");
            let symbol_bytes = if site.kind == "removed_struct" {
                previous.context("Missing previous record")?.1
            } else {
                bytes
            };
            let symbol = site
                .name
                .as_ref()
                .map(|r| std::str::from_utf8(&symbol_bytes[r.clone()]))
                .transpose()?;
            if self.signal == Signal::Protocol && !symbol.is_some_and(|s| self.names.contains(s)) {
                continue;
            }
            let mut row = super::syntax_evidence::span_diagnostic(
                &result.id,
                path,
                language,
                site.kind,
                site.lines.clone(),
                site.bytes.clone(),
                self.guidance,
            );
            if let Some(line) = site.related_line {
                row.evidence["related_line"] = serde_json::json!(line);
            }
            if let Some(symbol) = symbol {
                row.evidence["symbol"] = serde_json::json!(symbol);
            }
            match site.observation {
                Observation::Syntax => (),
                Observation::Layout(change) => {
                    row.evidence["resolution"] = serde_json::json!("base and current field tokens");
                    row.evidence["baseline_path"] =
                        serde_json::json!(previous.map(|(path, _)| path));
                    row.evidence["change_kind"] = serde_json::json!(change);
                }
                Observation::Slots { expected, supplied } => {
                    row.evidence["expected_arguments"] = expected.into();
                    row.evidence["supplied_arguments"] = supplied.into();
                }
                Observation::Conversion {
                    argument,
                    expected,
                    observed,
                } => {
                    row.evidence["argument_index"] = argument.into();
                    row.evidence["expected_type"] = expected.into();
                    row.evidence["observed_type"] = observed.into();
                }
                Observation::Fields { assigned, declared } => {
                    row.evidence["assigned_fields"] = assigned.into();
                    row.evidence["declared_fields"] = serde_json::json!(declared);
                }
            }
            result.push_buffered(&mut batch, row)?;
        }
        ensure!(Instant::now() < deadline, "C/C++ review deadline exceeded");
        Ok(batch)
    }
}

#[cfg(test)]
#[path = "native_context_tests.rs"]
mod tests;
