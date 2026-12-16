//! Jupiter's legacy XML reporter writes the engine unique ID alongside each
//! testcase. A display name alone cannot identify an overload or invocation.
use super::{
    Tests,
    junit_validation::{self, Status},
    test_inventory::{Inventory, Key, validate_text},
};
use crate::{
    config::ReportFormat,
    source_analysis::syntax::runner_declarations::{Form, JavaKind},
};
use anyhow::{Context, Result, bail, ensure};
use roxmltree::Node;

pub(super) fn parse(text: &str, inventory: &mut Inventory<'_>) -> Result<Tests> {
    let xml = super::xml_header::normalize(ReportFormat::Junit, text)?;
    let document = crate::adapters::xml_document::parse(&xml)?;
    let root = document.root_element();
    ensure!(
        root.has_tag_name("testsuite")
            && root.attribute("name") == Some("JUnit Jupiter")
            && ["tests", "failures", "errors", "skipped"]
                .iter()
                .all(|key| root.has_attribute(*key)),
        "Expected a Jupiter XML testsuite with complete counters"
    );
    let (tests, retries) = junit_validation::visit(root, |case, status| {
        let outcome = match status {
            Status::Passed => "passed",
            Status::Skipped => "skipped",
            Status::Disabled => "disabled",
            Status::Failed => "failed",
            Status::Error => "error",
            Status::Flaky => bail!("Jupiter inventory requires a single attempt per instance"),
        };
        let (id, display) = identity(case)?;
        let (symbol, kind, name) = decode(id)?;
        let (class, _) = symbol.split_once('#').context("Missing Jupiter class")?;
        ensure!(
            case.attribute("classname") == Some(class)
                && case
                    .attribute("name")
                    .is_some_and(|raw| raw.replace(", ", ",") == name),
            "Jupiter testcase contradicts its unique ID"
        );
        let key = Key::Java(key(&symbol)?);
        let declaration = inventory.lookup(&key)?;
        ensure!(
            declaration.site.form == Form::Java(kind)
                || (kind == JavaKind::Template
                    && declaration.site.form == Form::Java(JavaKind::Parameterized)),
            "Jupiter invocation does not match the Java test annotation"
        );
        ensure!(
            compatible(&declaration.site.symbol, &symbol)?,
            "Jupiter invocation contradicts a qualified Java parameter"
        );
        inventory.observe(&key, id.into(), display.into(), outcome)
    })?;
    ensure!(
        retries.is_none(),
        "Jupiter inventory requires a single attempt per instance"
    );
    Ok(tests)
}

fn identity<'a>(case: Node<'a, '_>) -> Result<(&'a str, &'a str)> {
    let mut identity = None;
    for output in case.children().filter(|n| n.has_tag_name("system-out")) {
        for text in output
            .children()
            .filter(Node::is_text)
            .filter_map(|n| n.text())
        {
            let mut lines = text.lines().map(str::trim).filter(|s| !s.is_empty());
            let Some(id) = lines.next().and_then(|l| l.strip_prefix("unique-id: ")) else {
                continue;
            };
            let display = lines
                .next()
                .and_then(|l| l.strip_prefix("display-name: "))
                .context("Missing Jupiter display name")?;
            validate_text(id, "Jupiter unique ID")?;
            validate_text(display, "Jupiter display name")?;
            ensure!(
                identity.is_none() && lines.next().is_none(),
                "Ambiguous Jupiter identity"
            );
            identity = Some((id, display));
        }
    }
    identity.context("Missing Jupiter unique ID")
}

fn decode(id: &str) -> Result<(String, JavaKind, String)> {
    let parts = id
        .strip_prefix("[engine:junit-jupiter]/")
        .context("Unknown Jupiter engine")?;
    let mut segments = parts.split('/').map(|segment| {
        let (kind, value) = segment
            .strip_prefix('[')?
            .strip_suffix(']')?
            .split_once(':')?;
        if value.is_empty() || value.contains(['[', ']']) {
            return None;
        }
        let index = matches!(
            kind,
            "test-template-invocation" | "dynamic-container" | "dynamic-test"
        );
        (index || !value.contains('#')).then_some((kind, value))
    });
    let Some(Some(("class", owner))) = segments.next() else {
        bail!("Missing Jupiter class")
    };
    let mut owner = owner.to_owned();
    let (kind, method) = loop {
        match segments.next().flatten() {
            Some(("nested-class", child)) => {
                owner.push('$');
                owner.push_str(child);
            }
            Some(("method", name)) => break (JavaKind::Ordinary, name),
            Some(("test-template", name)) => break (JavaKind::Template, name),
            Some(("test-factory", name)) => break (JavaKind::Factory, name),
            _ => bail!("Unknown Jupiter method segment"),
        }
    };
    let symbol = format!("{owner}#{}", method.replace(", ", ","));
    let normalized = key(&symbol)?;
    let mut name = normalized
        .split_once('#')
        .context("Missing Jupiter method")?
        .1
        .to_owned();
    let mut terminal = kind == JavaKind::Ordinary;
    for segment in segments {
        ensure!(!terminal, "Extra Jupiter invocation segment");
        let (tag, number) = segment.context("Invalid Jupiter invocation segment")?;
        terminal = match (kind, tag) {
            (JavaKind::Factory, "dynamic-container") => false,
            (JavaKind::Factory, "dynamic-test")
            | (JavaKind::Template, "test-template-invocation") => true,
            _ => bail!("Unexpected Jupiter invocation kind"),
        };
        let index = number
            .strip_prefix('#')
            .context("Missing Jupiter invocation index")?;
        ensure!(
            index
                .parse::<usize>()
                .is_ok_and(|n| n > 0 && n.to_string() == index),
            "Invalid Jupiter invocation index"
        );
        name.push('[');
        name.push_str(index);
        name.push(']');
    }
    ensure!(terminal, "Incomplete Jupiter invocation");
    Ok((symbol, kind, name))
}

fn parameters(symbol: &str) -> Result<(&str, Vec<&str>)> {
    let (name, args) = symbol
        .strip_suffix(')')
        .and_then(|s| s.split_once('('))
        .context("Invalid Java method signature")?;
    ensure!(
        name.split_once('#')
            .is_some_and(|(owner, method)| !owner.is_empty()
                && !method.is_empty()
                && !method.contains('#')),
        "Expected class and method in Java signature"
    );
    let args: Vec<_> = if args.is_empty() {
        Vec::new()
    } else {
        args.split(',').collect()
    };
    for arg in &args {
        ensure!(
            !arg.is_empty() && !arg.ends_with('.') && !arg.contains(['<', '>', '(', ')', ' ', '#']),
            "Unsupported Java parameter signature"
        );
    }
    Ok((name, args))
}

/// XML displays simple parameter names. Ambiguous reductions are rejected
/// when constructing the index, before a runner can choose an overload.
pub(super) fn key(symbol: &str) -> Result<String> {
    let (name, args) = parameters(symbol)?;
    let simple: Vec<_> = args
        .iter()
        .map(|arg| arg.rsplit('.').next().unwrap_or(arg))
        .collect();
    Ok(format!("{name}({})", simple.join(",")))
}

fn compatible(declared: &str, actual: &str) -> Result<bool> {
    let (_, source) = parameters(declared)?;
    let (_, runtime) = parameters(actual)?;
    Ok(source.len() == runtime.len()
        && source
            .iter()
            .zip(runtime)
            .all(|(a, b)| !a.contains('.') || *a == b))
}
