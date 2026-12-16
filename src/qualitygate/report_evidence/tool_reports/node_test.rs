//! Native node:test reporter events. Only paired terminal events count.
//! Plans and both file and run summaries must agree with the observed tree.
use super::{
    Tests,
    test_inventory::{Inventory, Key, validate_text},
};
use crate::source_analysis::syntax::runner_declarations::Form;
use anyhow::{Context, Result, bail, ensure};
use serde::{Deserialize, de::IgnoredAny};
use std::{
    collections::{BTreeMap, BTreeSet},
    time::Instant,
};

#[derive(Deserialize)]
#[serde(tag = "type", content = "data")]
enum Event {
    #[serde(rename = "test:start")]
    Start(Location),
    #[serde(rename = "test:pass")]
    Pass(End),
    #[serde(rename = "test:fail")]
    Fail(End),
    #[serde(rename = "test:plan")]
    Plan {
        nesting: usize,
        count: usize,
        file: Option<String>,
        line: Option<usize>,
        column: Option<usize>,
    },
    #[serde(rename = "test:summary")]
    Summary {
        success: bool,
        counts: Counts,
        file: Option<String>,
    },
    // Scheduling events include a synthetic per-file test. They are not
    // terminal outcomes and cannot substitute for start/pass/fail.
    #[serde(
        rename = "test:enqueue",
        alias = "test:dequeue",
        alias = "test:complete",
        alias = "test:diagnostic",
        alias = "test:stdout",
        alias = "test:stderr"
    )]
    Auxiliary(IgnoredAny),
}

#[derive(Deserialize, PartialEq)]
struct Location {
    name: String,
    file: String,
    line: usize,
    column: usize,
    nesting: usize,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct End {
    #[serde(flatten)]
    location: Location,
    details: Details,
    test_number: usize,
    #[serde(default, deserialize_with = "marker")]
    skip: bool,
    #[serde(default, deserialize_with = "marker")]
    todo: bool,
}

#[derive(Deserialize)]
struct Details {
    #[serde(rename = "type")]
    kind: String,
}

fn marker<'de, D: serde::Deserializer<'de>>(de: D) -> Result<bool, D::Error> {
    #[derive(Deserialize)]
    #[serde(untagged)]
    enum Mark {
        Flag(bool),
        Reason(String),
    }
    match Mark::deserialize(de)? {
        Mark::Flag(flag) => Ok(flag),
        Mark::Reason(reason) if !reason.trim().is_empty() => Ok(true),
        _ => Err(serde::de::Error::custom("Empty Node skip/todo reason")),
    }
}

#[derive(Default, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
struct Counts {
    tests: usize,
    passed: usize,
    failed: usize,
    skipped: usize,
    todo: usize,
    cancelled: usize,
    suites: usize,
    top_level: usize,
}

impl Counts {
    fn record(&mut self, end: &End, failed: bool, suite: bool) {
        self.top_level += usize::from(end.location.nesting == 0);
        if suite {
            self.suites += 1;
            return;
        }
        self.tests += 1;
        if end.skip {
            self.skipped += 1;
        } else if end.todo {
            self.todo += 1;
        } else if failed {
            self.failed += 1;
        } else {
            self.passed += 1;
        }
    }
}

struct Frame {
    start: Location,
    ordinal: usize,
    children: usize,
    failed_child: bool,
    plan: bool,
}

#[derive(Default)]
struct Run {
    stack: Vec<Frame>,
    counts: Counts,
    per_file: BTreeMap<String, Counts>,
    closed: BTreeSet<String>,
    plan: bool,
    summary: bool,
}

pub(super) fn parse(text: &str, inventory: &mut Inventory<'_>) -> Result<Tests> {
    let mut run = Run::default();
    for (number, line) in text.lines().enumerate() {
        ensure!(
            number < 200_000 && Instant::now() < inventory.deadline,
            "Node event budget exceeded"
        );
        ensure!(!run.summary, "Unexpected event after final Node summary");
        let event: Event = serde_json::from_str(line)
            .with_context(|| format!("Invalid Node event on row {}", number + 1))?;
        match event {
            Event::Auxiliary(_) => {}
            Event::Start(start) => {
                validate_text(&start.name, "Node title")?;
                validate_text(&start.file, "Node file")?;
                ensure!(
                    !run.plan
                        && !run.closed.contains(&start.file)
                        && start.nesting == run.stack.len()
                        && start.nesting < 64,
                    "Out-of-order Node test start"
                );
                let ordinal = if let Some(parent) = run.stack.last() {
                    ensure!(!parent.plan, "Node case started after its parent plan");
                    parent.children + 1
                } else {
                    run.counts.top_level + 1
                };
                run.stack.push(Frame {
                    start,
                    ordinal,
                    children: 0,
                    failed_child: false,
                    plan: false,
                });
            }
            Event::Pass(end) => run.end(inventory, end, false)?,
            Event::Fail(end) => run.end(inventory, end, true)?,
            Event::Plan {
                nesting,
                count,
                file,
                line,
                column,
            } => {
                ensure!(
                    nesting == run.stack.len(),
                    "Unexpected Node test plan depth"
                );
                if let Some(frame) = run.stack.last_mut() {
                    ensure!(
                        !frame.plan
                            && frame.children == count
                            && file.as_ref() == Some(&frame.start.file)
                            && line == Some(frame.start.line)
                            && column == Some(frame.start.column),
                        "Contradictory Node child plan"
                    );
                    frame.plan = true;
                } else {
                    ensure!(
                        !run.plan
                            && count == run.counts.top_level
                            && file.is_none()
                            && line.is_none()
                            && column.is_none(),
                        "Contradictory Node test plan"
                    );
                    run.plan = true;
                }
            }
            Event::Summary {
                success,
                counts,
                file,
            } => {
                ensure!(
                    run.stack.is_empty()
                        && success == (counts.failed == 0)
                        && counts.cancelled == 0,
                    "Node run cancelled or summary contradicts outcomes"
                );
                if let Some(file) = file {
                    ensure!(
                        !run.plan
                            && run.per_file.remove(&file) == Some(counts)
                            && run.closed.insert(file),
                        "Contradictory Node file summary"
                    );
                } else {
                    ensure!(
                        run.plan && run.counts == counts && run.per_file.is_empty(),
                        "Node run summary disagrees with terminal events or file summaries"
                    );
                    run.summary = true;
                }
            }
        }
    }
    ensure!(run.summary, "Missing terminal Node test summary");
    Ok(Tests {
        executed: run.counts.passed + run.counts.failed,
        failures: run.counts.failed,
        skipped: run.counts.skipped + run.counts.todo,
        ..Default::default()
    })
}

impl Run {
    fn end(&mut self, inventory: &mut Inventory<'_>, end: End, failed: bool) -> Result<()> {
        let current = self
            .stack
            .pop()
            .context("Node terminal event without a start")?;
        ensure!(
            current.start == end.location
                && current.ordinal == end.test_number
                && (current.children == 0 || current.plan)
                && !(end.skip && (end.todo || failed)),
            "Node terminal event contradicts its start, sequence or plan"
        );
        let suite = match end.details.kind.as_str() {
            "test" => false,
            "suite" => true,
            _ => bail!("Unknown Node test kind"),
        };
        let start = &end.location;
        let file = inventory.file(&start.file)?;
        let key = Key::Node(file.clone(), start.line, start.column);
        let Form::Node {
            suite: expected,
            ref title,
            parent,
        } = inventory.lookup(&key)?.site.form
        else {
            bail!("Unexpected Node registration")
        };
        ensure!(
            suite == expected,
            "Node test and suite registration kinds differ"
        );
        ensure!(
            title.as_ref().is_none_or(|s| s == &start.name),
            "Node title contradicts its literal registration"
        );
        if let Some((line, column)) = parent {
            let outer = &self
                .stack
                .last()
                .context("Node subtest needs its declaring parent")?
                .start;
            ensure!(
                outer.file == start.file && (outer.line, outer.column) == (line, column),
                "Node subtest belongs to another parent"
            );
        }
        if !end.todo {
            ensure!(
                !current.failed_child || failed,
                "Node parent passed despite a failing child"
            );
            ensure!(
                !suite || !failed || current.failed_child,
                "Failed Node suite without a failing child"
            );
        }
        if let Some(parent) = self.stack.last_mut() {
            parent.children += 1;
            parent.failed_child |= failed && !end.todo;
        }
        self.counts.record(&end, failed, suite);
        self.per_file
            .entry(start.file.clone())
            .or_default()
            .record(&end, failed, suite);
        let sequence = self
            .stack
            .iter()
            .map(|p| p.ordinal.to_string())
            .chain(std::iter::once(current.ordinal.to_string()))
            .collect::<Vec<_>>()
            .join(".");
        let id = format!(
            "{file}:{}:{}#{sequence} {}",
            start.line, start.column, start.name
        );
        let outcome = if end.todo {
            "todo"
        } else if end.skip {
            "skipped"
        } else if failed {
            "failed"
        } else {
            "passed"
        };
        inventory.observe(&key, id, end.location.name, outcome)
    }
}
