use super::json_budget::Budget;
use super::*;
use anyhow::{Context, Result, bail};
use roxmltree::Node;

pub(super) fn parse_with_budget(
    format: ReportFormat,
    text: &str,
    mut budget: Budget,
    expected: &mut ExpectedCases<'_>,
) -> Result<Data> {
    let text = super::xml_header::normalize(format, text)?;
    let document = crate::adapters::xml_document::parse(&text)?;
    let root = document.root_element();
    let mut data = Data::default();
    let valid_root = match format {
        ReportFormat::Junit => ["testsuite", "testsuites"].contains(&root.tag_name().name()),
        ReportFormat::Checkstyle => root.has_tag_name("checkstyle"),
        ReportFormat::Spotbugs => root.has_tag_name("BugCollection"),
        ReportFormat::Pmd | ReportFormat::PmdWithSuppressed => root.has_tag_name("pmd"),
        ReportFormat::Cobertura => root.has_tag_name("coverage"),
        ReportFormat::Jacoco => root.has_tag_name("report"),
        _ => false,
    };
    if !valid_root {
        bail!("Unexpected XML root for {format:?}");
    }
    match format {
        ReportFormat::Junit => junit(root, &mut data, &mut budget, expected)?,
        ReportFormat::Checkstyle | ReportFormat::Pmd | ReportFormat::PmdWithSuppressed => {
            file_diagnostics(format, root, &mut data, &mut budget)?
        }
        ReportFormat::Spotbugs => spotbugs(root, &mut data, &mut budget)?,
        ReportFormat::Cobertura | ReportFormat::Jacoco => {
            super::cobertura::xml(format, root, &mut data)?
        }
        _ => unreachable!(),
    }
    Ok(data)
}

fn junit(
    root: Node<'_, '_>,
    data: &mut Data,
    budget: &mut Budget,
    expected: &mut ExpectedCases<'_>,
) -> Result<()> {
    use super::junit_validation::{Status, visit};
    let (tests, retries) = visit(root, |case, status| {
        expected.observe(case, status);
        if !matches!(status, Status::Failed | Status::Error) {
            return Ok(());
        }
        let class = case.attribute("classname").unwrap_or("");
        let name = case.attribute("name").unwrap_or("");
        let symbol = format!("{class}#{name}");
        let mut message = String::new();
        for node in case
            .children()
            .filter(|node| node.has_tag_name("failure") || node.has_tag_name("error"))
        {
            if let Some(detail) = [node.attribute("message"), node.text()]
                .into_iter()
                .flatten()
                .find(|text| !text.trim().is_empty())
            {
                if !message.is_empty() {
                    message.push_str("; ");
                }
                message.push_str(detail);
            }
        }
        // Some producers (including libtest) emit a marker with no text.
        // Include the identity once even if several assertion records are empty.
        if message.is_empty() {
            message = match (class.is_empty(), name.is_empty()) {
                (false, false) => format!("Test {symbol} failed"),
                (true, false) => format!("Test {name} failed"),
                (false, true) => format!("Test in {class} failed"),
                (true, true) => "Test failed".to_owned(),
            };
        }
        budget.push(
            &mut data.issues,
            Issue {
                tool: None,
                locations: vec![],
                rule: "test-failure".into(),
                file: case.attribute("file").map(Into::into),
                line: optional_number(case, "line")?,
                message,
                symbol: Some(symbol),
            },
        )
    })?;
    data.tests = Some(tests);
    data.junit_retries = retries;
    Ok(())
}

fn file_diagnostics(
    format: ReportFormat,
    root: Node<'_, '_>,
    data: &mut Data,
    budget: &mut Budget,
) -> Result<()> {
    let tag = if format == ReportFormat::Checkstyle {
        "error"
    } else {
        "violation"
    };
    for issue in root.descendants().filter(|node| node.has_tag_name(tag)) {
        let file = issue
            .ancestors()
            .find(|node| node.has_tag_name("file"))
            .and_then(|node| node.attribute("name"))
            .context("Static diagnostic has no file name")?;
        let rule = if format == ReportFormat::Checkstyle {
            issue.attribute("source")
        } else {
            issue.attribute("rule")
        }
        .unwrap_or(tag);
        let message = issue
            .attribute("message")
            .or_else(|| issue.text())
            .context("Diagnostic message missing")?;
        let line = optional_number(
            issue,
            if format == ReportFormat::Checkstyle {
                "line"
            } else {
                "beginline"
            },
        )?;
        budget.push(
            &mut data.issues,
            Issue {
                tool: None,
                locations: vec![],
                rule: rule.into(),
                file: Some(file.into()),
                line,
                message: message.trim().into(),
                symbol: None,
            },
        )?;
    }
    if root.descendants().any(|node| {
        node.has_tag_name("error") && format != ReportFormat::Checkstyle
            || node.has_tag_name("configerror")
    }) {
        bail!("Static analyzer reported an execution/configuration error");
    }
    if format == ReportFormat::PmdWithSuppressed {
        pmd_suppressions(root, data, budget)?;
    }
    Ok(())
}

fn pmd_suppressions(root: Node<'_, '_>, data: &mut Data, budget: &mut Budget) -> Result<()> {
    for node in root
        .children()
        .filter(|node| node.has_tag_name("suppressedviolation"))
    {
        let file = pmd_suppression_attribute(node, "filename")?;
        let kind = pmd_suppression_attribute(node, "suppressiontype")?;
        let message = pmd_suppression_attribute(node, "msg")?;
        // The PMD XML renderer omits the original rule and source line.
        budget.push(
            &mut data.issues,
            Issue {
                tool: Some("pmd".into()),
                locations: vec![],
                rule: "pmd-suppressed".into(),
                file: Some(file.into()),
                line: None,
                message: format!("PMD suppressed finding ({kind}): {message}"),
                symbol: None,
            },
        )?;
    }
    Ok(())
}

fn pmd_suppression_attribute<'a>(node: Node<'a, '_>, name: &str) -> Result<&'a str> {
    node.attribute(name)
        .filter(|value| !value.trim().is_empty())
        .with_context(|| format!("PMD suppressed violation lacks {name}"))
}

fn spotbugs(root: Node<'_, '_>, data: &mut Data, budget: &mut Budget) -> Result<()> {
    if root.descendants().any(|node| node.has_tag_name("Error")) {
        bail!("SpotBugs reported an analysis error");
    }
    for bug in root
        .descendants()
        .filter(|node| node.has_tag_name("BugInstance"))
    {
        let source = bug
            .descendants()
            .find(|node| {
                node.has_tag_name("SourceLine") && node.attribute("primary") == Some("true")
            })
            .or_else(|| {
                bug.descendants()
                    .find(|node| node.has_tag_name("SourceLine"))
            });
        budget.push(
            &mut data.issues,
            Issue {
                tool: None,
                locations: vec![],
                rule: bug
                    .attribute("type")
                    .context("SpotBugs bug type missing")?
                    .into(),
                file: source
                    .and_then(|node| {
                        node.attribute("sourcepath")
                            .or_else(|| node.attribute("sourcefile"))
                    })
                    .map(Into::into),
                line: source
                    .map(|node| optional_number(node, "start"))
                    .transpose()?
                    .flatten(),
                message: bug
                    .children()
                    .find(|node| {
                        node.has_tag_name("LongMessage") || node.has_tag_name("ShortMessage")
                    })
                    .and_then(|node| node.text())
                    .unwrap_or_else(|| bug.attribute("type").unwrap_or("Bug"))
                    .into(),
                symbol: bug
                    .descendants()
                    .find(|node| node.has_tag_name("Method"))
                    .and_then(|node| node.attribute("name"))
                    .map(Into::into),
            },
        )?;
    }
    Ok(())
}

pub(super) fn optional_number(node: Node<'_, '_>, name: &str) -> Result<Option<usize>> {
    node.attribute(name)
        .map(|value| {
            value
                .parse()
                .with_context(|| format!("Invalid XML numeric attribute {name}"))
        })
        .transpose()
}

pub(super) fn number(node: Node<'_, '_>, name: &str) -> Result<usize> {
    optional_number(node, name)?.with_context(|| format!("Missing XML numeric attribute {name}"))
}
