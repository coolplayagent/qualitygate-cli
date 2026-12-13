//! One bounded traversal for ordinary, named and paired JUnit evidence.
use super::{JunitRetries, Tests};
use anyhow::{Result, bail};
use roxmltree::Node;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Status {
    Passed,
    Failed,
    Error,
    Skipped,
    Disabled,
    Flaky,
}

#[derive(Default)]
struct Counts {
    tests: Tests,
    retries: JunitRetries,
    errors: usize,
    disabled_min: usize,
    disabled_max: usize,
}

impl Counts {
    fn record(&mut self, status: Status, explicit_run: bool) {
        match status {
            Status::Disabled => {
                self.tests.disabled += 1;
                self.tests.skipped += 1;
            }
            Status::Skipped => self.tests.skipped += 1,
            _ => {
                self.tests.executed += 1;
                self.tests.failures +=
                    usize::from(matches!(status, Status::Failed | Status::Error));
                self.errors += usize::from(status == Status::Error);
                self.tests.flaky += usize::from(status == Status::Flaky);
            }
        }
        self.disabled_min += usize::from(status == Status::Disabled);
        self.disabled_max += usize::from(status == Status::Disabled || explicit_run);
    }

    fn merge(&mut self, other: Self) {
        // Input is bounded to 100,000 XML nodes. Each case enters a suite once.
        self.tests.executed += other.tests.executed;
        self.tests.skipped += other.tests.skipped;
        self.tests.failures += other.tests.failures;
        self.tests.disabled += other.tests.disabled;
        self.tests.flaky += other.tests.flaky;
        self.retries.extra_failures += other.retries.extra_failures;
        self.retries.extra_errors += other.retries.extra_errors;
        self.retries.attempt_counter_sets += other.retries.attempt_counter_sets;
        self.errors += other.errors;
        self.disabled_min += other.disabled_min;
        self.disabled_max += other.disabled_max;
    }

    fn validate(&mut self, suite: Node<'_, '_>) -> Result<()> {
        let t = &self.tests;
        let total = t.executed + t.skipped;
        let failures = t.failures - self.errors;
        let extra = self.retries.extra_failures + self.retries.extra_errors;
        let counter = |name| super::xml_reports::optional_number(suite, name);
        let declared_tests = counter("tests")?;
        let declared_failures = counter("failures")?;
        let declared_errors = counter("errors")?;
        // Surefire can count attempts in all three suite counters while
        // merging them into one testcase. Never mix the two interpretations.
        if extra > 0 && declared_tests == Some(total + extra) {
            let expected_failures = failures + self.retries.extra_failures;
            let expected_errors = self.errors + self.retries.extra_errors;
            if declared_failures != Some(expected_failures)
                || declared_errors != Some(expected_errors)
            {
                bail!(
                    "JUnit attempt counters require failures={expected_failures} and errors={expected_errors} for {} attempts (declared failures={declared_failures:?}, errors={declared_errors:?})",
                    total + extra
                );
            }
            self.retries.attempt_counter_sets += 1;
        } else {
            check_counter("tests", declared_tests, total)?;
            check_counter("failures", declared_failures, failures)?;
            check_counter("errors", declared_errors, self.errors)?;
        }
        check_counter("skipped", counter("skipped")?, t.skipped - t.disabled)?;
        // GoogleTest can explicitly run disabled tests. Its disabled count refers to
        // registration, whereas status=notrun identifies actual non-execution.
        if let Some(value) = counter("disabled")? {
            if !(self.disabled_min..=self.disabled_max).contains(&value) {
                bail!(
                    "JUnit disabled counter cannot be reconciled with testcase execution (declared {value}, expected {}..={})",
                    self.disabled_min,
                    self.disabled_max
                );
            }
            self.disabled_min = value;
            self.disabled_max = value;
        }
        Ok(())
    }
}

fn check_counter(name: &str, declared: Option<usize>, expected: usize) -> Result<()> {
    if let Some(value) = declared
        && value != expected
    {
        bail!(
            "JUnit {name} counter contradicts testcase records (declared {value}, observed {expected})"
        );
    }
    Ok(())
}

pub(super) fn visit<'a, 'input>(
    root: Node<'a, 'input>,
    mut observe: impl FnMut(Node<'a, 'input>, Status) -> Result<()>,
) -> Result<(Tests, Option<JunitRetries>)> {
    let counts = suite(root, &mut observe)?;
    let retries = counts.retries;
    let retried = retries.extra_failures != 0 || retries.extra_errors != 0;
    Ok((counts.tests, retried.then_some(retries)))
}

// The shared XML parser checks depth <= 32 before constructing the tree.
// Accumulate on the active suite stack instead of retaining all document nodes.
fn suite<'a, 'input>(
    node: Node<'a, 'input>,
    observe: &mut impl FnMut(Node<'a, 'input>, Status) -> Result<()>,
) -> Result<Counts> {
    let mut counts = Counts::default();
    for child in node.children().filter(Node::is_element) {
        match child.tag_name().name() {
            "testsuite" | "testsuites" => counts.merge(suite(child, observe)?),
            "testcase" => {
                if !node.has_tag_name("testsuite") {
                    bail!("JUnit testcase must be a direct child of a testsuite");
                }
                let run = child.attribute("status");
                let status = classify(child, run, &mut counts.retries)?;
                counts.record(status, run == Some("run"));
                observe(child, status)?;
            }
            _ => check_extension(child)?,
        }
    }
    counts.validate(node)?;
    Ok(counts)
}

fn check_extension(node: Node<'_, '_>) -> Result<()> {
    for item in node.descendants().filter(Node::is_element) {
        match item.tag_name().name() {
            "testcase" | "testsuite" | "testsuites" => {
                bail!("JUnit suite or testcase has an unsupported parent")
            }
            "error" | "failure" | "skipped" | "flakyFailure" | "flakyError" | "rerunFailure"
            | "rerunError" => bail!("JUnit outcome outside a testcase"),
            _ => {}
        }
    }
    Ok(())
}

fn classify(case: Node<'_, '_>, run: Option<&str>, retries: &mut JunitRetries) -> Result<Status> {
    let mut outcome = None;
    let mut flaky = false;
    let mut rerun = false;
    for child in case.children().filter(Node::is_element) {
        let status = match child.tag_name().name() {
            "failure" => Some(Status::Failed),
            "error" => Some(Status::Error),
            "skipped" => Some(Status::Skipped),
            tag @ ("flakyFailure" | "flakyError" | "rerunFailure" | "rerunError") => {
                flaky |= tag.starts_with("flaky");
                rerun |= tag.starts_with("rerun");
                if tag.ends_with("Failure") {
                    retries.extra_failures += 1;
                } else {
                    retries.extra_errors += 1;
                }
                None
            }
            _ => {
                check_extension(child)?;
                continue;
            }
        };
        if let Some(status) = status
            && let Some(previous) = outcome.replace(status)
            && (status != Status::Failed || previous != status)
        {
            bail!("JUnit testcase has contradictory outcomes");
        }
        for nested in child.children().filter(Node::is_element) {
            check_extension(nested)?;
        }
    }
    if flaky && outcome.is_some()
        || rerun && !flaky && !matches!(outcome, Some(Status::Failed | Status::Error))
    {
        bail!("JUnit testcase has missing or contradictory retry outcomes");
    }
    let attributes = [run, case.attribute("result")];
    let status = outcome.unwrap_or_else(|| {
        if flaky {
            Status::Flaky
        } else if attributes
            .iter()
            .any(|v| matches!(v, Some("notrun" | "disabled" | "suppressed")))
        {
            Status::Disabled
        } else if attributes
            .iter()
            .any(|v| matches!(v, Some("skipped" | "ignored")))
        {
            Status::Skipped
        } else {
            Status::Passed
        }
    });
    for value in attributes.into_iter().flatten() {
        let agrees = match value {
            "notrun" | "disabled" | "suppressed" => status == Status::Disabled,
            "skipped" | "ignored" => status == Status::Skipped,
            "completed" => !matches!(status, Status::Skipped | Status::Disabled),
            "run" => status != Status::Disabled,
            "passed" | "success" => matches!(status, Status::Passed | Status::Flaky),
            "failed" | "failure" => matches!(status, Status::Failed | Status::Error),
            "error" => status == Status::Error,
            _ => false,
        };
        if !agrees {
            bail!("Unsupported or contradictory JUnit testcase status/result");
        }
    }
    Ok(status)
}
