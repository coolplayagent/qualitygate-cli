//! Structured review signals for Java, Python, Go, Shell and TypeScript/JavaScript.
use crate::adapters::diagnostic_budget::BuiltinResult;
use crate::adapters::language_bindings::{Go, Java, TypeScript};
use crate::adapters::syntax::{
    self,
    java_types::JavaTypes,
    python_calls::{self, Python, Target},
    review::{self, CallTarget, ChangedCall, View},
};
use crate::adapters::{language_shell, parallel};
use crate::report_evidence::report::diagnostic;
use crate::source_analysis::typescript_calls;
use crate::{
    config::RuleSetting,
    domain::{Diagnostic, Range, rule_guidance},
    snapshot::{Change, Snapshot},
};
use anyhow::{Context, Result, ensure};
use globset::{Glob, GlobSetBuilder};
use std::{
    ops::Range as Bytes,
    time::{Duration, Instant},
};
use tree_sitter::Node;

/// Resolve the policy ID once. Calls use the shared call index, while node
/// matchers specify the syntax needed by both binding and signal detection.
#[derive(Clone, Copy)]
enum Matcher {
    Calls(CallTarget),
    Nodes(&'static [&'static str], Signal),
}

#[derive(Clone, Copy)]
enum Signal {
    Present,
    EmptyCatch,
    JavaCall(JavaMethod),
    FinallyExit,
    ThreadStop,
    BareExcept,
    GlobalInFunction,
    NoneComparison,
    LambdaAssignment,
    SqlFormat,
    MutableDefault,
    GoUnsafe,
    GoExit,
    ImportName(&'static str),
    RelativeImport,
    Shell(language_shell::Pattern),
    WithStatement,
    VarDeclaration,
    ImplicitArguments,
    LooseEquality,
}

#[derive(Clone, Copy)]
enum JavaMethod {
    GarbageCollection,
    ThreadYield,
    ImplicitLocale,
}

fn syntax_rule(id: &str) -> Result<(&'static str, Matcher)> {
    use Matcher::{Calls, Nodes};
    use language_shell::Pattern;

    Ok(match id {
        "java-empty-catch" => ("java", Nodes(&["catch_clause"], Signal::EmptyCatch)),
        "java-manual-gc" => (
            "java",
            Nodes(Java::KINDS, Signal::JavaCall(JavaMethod::GarbageCollection)),
        ),
        "java-thread-yield" => (
            "java",
            Nodes(Java::KINDS, Signal::JavaCall(JavaMethod::ThreadYield)),
        ),
        "java-implicit-locale" => (
            "java",
            Nodes(
                &["method_invocation"],
                Signal::JavaCall(JavaMethod::ImplicitLocale),
            ),
        ),
        "java-finally-exit" => ("java", Nodes(JavaTypes::KINDS, Signal::FinallyExit)),
        "java-thread-stop" => ("java", Nodes(JavaTypes::KINDS, Signal::ThreadStop)),
        "py-bare-except" => ("python", Nodes(&["except_clause"], Signal::BareExcept)),
        "py-no-global-in-function" => (
            "python",
            Nodes(&["global_statement"], Signal::GlobalInFunction),
        ),
        "py-none-comparison" => (
            "python",
            Nodes(&["comparison_operator"], Signal::NoneComparison),
        ),
        "py-walrus-operator" => ("python", Nodes(&["named_expression"], Signal::Present)),
        "py-lambda-assignment" => ("python", Nodes(&["assignment"], Signal::LambdaAssignment)),
        "py-sql-string-format" => ("python", Nodes(&["call"], Signal::SqlFormat)),
        "py-mutable-default-argument" => {
            ("python", Nodes(python_calls::KINDS, Signal::MutableDefault))
        }
        "py-eval-exec" => ("python", Calls(CallTarget::Evaluate)),
        "py-tempfile-mktemp" => ("python", Calls(CallTarget::Mktemp)),
        "py-assert-in-production" => ("python", Nodes(&["assert_statement"], Signal::Present)),
        "go-unsafe-package" => ("go", Nodes(Go::KINDS, Signal::GoUnsafe)),
        "go-os-exit" => ("go", Nodes(Go::KINDS, Signal::GoExit)),
        "go-import-alias" => (
            "go",
            Nodes(&["import_spec"], Signal::ImportName("package_identifier")),
        ),
        "go-dot-import" => ("go", Nodes(&["import_spec"], Signal::ImportName("dot"))),
        "go-relative-import-path" => ("go", Nodes(&["import_spec"], Signal::RelativeImport)),
        "shell-eval" => ("shell", Nodes(&[], Signal::Shell(Pattern::Eval))),
        "shell-alias" => ("shell", Nodes(&[], Signal::Shell(Pattern::Alias))),
        "shell-chmod-read" => ("shell", Nodes(&[], Signal::Shell(Pattern::ChmodRead))),
        "shell-trap-uncapturable" => (
            "shell",
            Nodes(&[], Signal::Shell(Pattern::UncapturableTrap)),
        ),
        "shell-assignment-spaces" => (
            "shell",
            Nodes(&[], Signal::Shell(Pattern::AssignmentSpaces)),
        ),
        "shell-comparison-spaces" => (
            "shell",
            Nodes(&[], Signal::Shell(Pattern::ComparisonSpaces)),
        ),
        "ts-no-with" => (
            "typescript",
            Nodes(&["with_statement"], Signal::WithStatement),
        ),
        "ts-no-var" => (
            "typescript",
            Nodes(
                &["variable_declaration", "for_in_statement"],
                Signal::VarDeclaration,
            ),
        ),
        "ts-no-arguments" => ("typescript", Nodes(&[], Signal::ImplicitArguments)),
        "ts-no-alert" => ("typescript", Calls(CallTarget::Dialog)),
        "ts-no-eval" => ("typescript", Calls(CallTarget::Evaluate)),
        "ts-no-new-function" => ("typescript", Calls(CallTarget::Function)),
        "ts-no-implied-eval" => ("typescript", Calls(CallTarget::StringTimer)),
        "ts-eqeqeq" => (
            "typescript",
            Nodes(&["binary_expression"], Signal::LooseEquality),
        ),
        "ts-no-debugger" => (
            "typescript",
            Nodes(&["debugger_statement"], Signal::Present),
        ),
        _ => anyhow::bail!("Unsupported language syntax rule: {id}"),
    })
}

pub(crate) fn evaluate(
    result: &mut BuiltinResult,
    setting: &RuleSetting,
    snapshot: &Snapshot,
    cache: Option<&syntax::Cache>,
    guidance: Option<&rule_guidance::Diagnostic>,
) -> Result<()> {
    let (expected, matcher) = syntax_rule(&result.id)?;
    ensure!(
        setting.parameters.get("languages") == Some(&serde_json::json!([expected])),
        "{} requires languages: [{expected}]",
        result.id
    );
    if let Some(guidance) = guidance {
        result.prepare_literal(guidance)?;
    }
    let paths: Vec<String> = setting
        .parameters
        .get("paths")
        .map(|paths| serde_json::from_value(paths.clone()))
        .transpose()?
        .unwrap_or_default();
    let mut paths_filter = GlobSetBuilder::new();
    for path in paths {
        paths_filter.add(Glob::new(&path)?);
    }
    let paths_filter = paths_filter.build()?;
    let mut sources = Vec::new();
    for (path, change) in &snapshot.changes {
        result.check_deadline()?;
        if change.kind == "deleted"
            || change.added_lines.is_empty()
            || !snapshot.includes(path)
            || (!paths_filter.is_empty() && !paths_filter.is_match(path))
        {
            continue;
        }
        let file = snapshot
            .files
            .get(path)
            .with_context(|| format!("Changed file is absent from snapshot: {path}"))?;
        if crate::domain::language::for_source(path, &file.bytes)
            .is_none_or(|language| language.name != expected)
        {
            continue;
        }
        let Matcher::Nodes(kinds, check) = matcher else {
            sources.push(CallInput {
                path,
                bytes: &file.bytes,
                change,
            });
            continue;
        };
        let deadline = result
            .deadline()
            .min(Instant::now() + Duration::from_secs(2));
        let mut work = 0;
        let parsed = syntax::review_tree(cache, path, expected, &file.bytes, deadline, || {
            if matches!(
                check,
                Signal::Shell(language_shell::Pattern::ComparisonSpaces)
            ) {
                let (tree, recovery_work) =
                    review::parse_shell_comparisons(&file.bytes, path, deadline)?;
                work = recovery_work;
                Ok(tree)
            } else {
                review::parse(&file.bytes, expected, path, deadline)
            }
        })?;
        let view = View::for_kinds(
            &parsed.tree,
            &file.bytes,
            &change.added_lines,
            deadline,
            work,
            kinds,
        )?;
        let mut bindings = Bindings::new(check, &view)?;
        for &node in &view.nodes {
            view.charge()?;
            let Some(focus) = signal(check, node, &view, &mut bindings)? else {
                continue;
            };
            if !view.changed(focus) {
                continue;
            }
            result.matched_entities += 1;
            result.push(span_diagnostic(
                &result.id,
                path,
                expected,
                node.kind(),
                review::lines(node),
                node.byte_range(),
                guidance,
            ))?;
        }
    }
    if let Matcher::Calls(target) = matcher {
        let batches = parallel::map_sources(
            &sources,
            result.deadline(),
            |source| source.bytes.len(),
            |source| inspect_calls(result, source, expected, target, cache, guidance),
        )?;
        for batch in batches {
            result.matched_entities += batch.len();
            result.diagnostics.extend(batch);
        }
    }
    result
        .metadata
        .insert("analysis".into(), serde_json::json!("language-syntax"));
    Ok(())
}

struct CallInput<'a> {
    path: &'a str,
    bytes: &'a [u8],
    change: &'a Change,
}

fn inspect_calls(
    result: &BuiltinResult,
    input: &CallInput<'_>,
    language: &'static str,
    target: CallTarget,
    cache: Option<&syntax::Cache>,
    guidance: Option<&rule_guidance::Diagnostic>,
) -> Result<Vec<Diagnostic>> {
    let CallInput {
        path,
        bytes,
        change,
    } = *input;
    let lines = &change.added_lines;
    let deadline = result
        .deadline()
        .min(Instant::now() + Duration::from_secs(2));
    let parse = || {
        syntax::review_tree(cache, path, language, bytes, deadline, || {
            review::parse(bytes, language, path, deadline)
        })
    };
    let mut findings = Vec::new();
    let mut emit = |kind, lines, bytes| {
        ensure!(
            Instant::now() < deadline,
            "Call review exceeded its deadline"
        );
        result.push_buffered(
            &mut findings,
            span_diagnostic(&result.id, path, language, kind, lines, bytes, guidance),
        )
    };
    if language == "python" && change.kind == "added" {
        // A complete call list from any of the five Python rules remains
        // valid after tree eviction. Only a miss or a partial multiline
        // selection needs tokens from this exact source.
        let tree = std::cell::OnceCell::new();
        let build_view = || {
            let parsed = match tree.get() {
                Some(parsed) => parsed,
                None => {
                    let parsed = parse()?;
                    tree.get_or_init(|| parsed)
                }
            };
            View::for_kinds(&parsed.tree, bytes, lines, deadline, 0, python_calls::KINDS)
        };
        let mut view = None;
        let calls = syntax::cached_python_calls(cache, path, bytes, deadline, || {
            python_calls::resolve(view.insert(build_view()?))
        })?;
        for site in calls
            .iter()
            .filter(|s| python_target(s.target) == Some(target))
        {
            let changed = if lines.contains(&site.lines.start_line) {
                true
            } else if let Some(end) = site.multiline_focus_end {
                let tokens = match &view {
                    Some(tokens) => tokens,
                    None => view.insert(build_view()?),
                };
                tokens.changed(site.bytes.start..end)
            } else {
                false
            };
            if changed {
                emit("call", site.lines.clone(), site.bytes.clone())?;
            }
        }
    } else {
        let calls = syntax::changed_calls(cache, path, language, bytes, lines, deadline, || {
            // Even when the tree exceeds the retention budget, later rules
            // can reuse the positions without parsing the file again.
            let parsed = parse()?;
            if language == "python" {
                let view = python_calls::edited_view(&parsed.tree, bytes, lines, deadline)?;
                changed_python_calls(&view)
            } else {
                let view = typescript_calls::edited_view(&parsed.tree, bytes, lines, deadline)?;
                typescript_calls::resolve(&view)
            }
        })?;
        for site in calls.iter().filter(|s| s.target == target) {
            emit(site.kind, site.lines.clone(), site.bytes.clone())?;
        }
    }
    ensure!(
        Instant::now() < deadline,
        "Call review exceeded its deadline"
    );
    Ok(findings)
}

fn python_target(target: Target) -> Option<CallTarget> {
    match target {
        Target::Evaluate => Some(CallTarget::Evaluate),
        Target::Mktemp => Some(CallTarget::Mktemp),
        _ => None,
    }
}

fn changed_python_calls(view: &View<'_>) -> Result<Vec<ChangedCall>> {
    let mut calls = Vec::new();
    for site in python_calls::resolve(view)? {
        let Some(target) = python_target(site.target) else {
            continue;
        };
        let end = site.multiline_focus_end.unwrap_or(site.bytes.start + 1);
        if view.changed(site.bytes.start..end) {
            calls.push(ChangedCall {
                target,
                kind: "call",
                lines: site.lines,
                bytes: site.bytes,
            });
        }
    }
    Ok(calls)
}

fn span_diagnostic(
    id: &str,
    path: &str,
    expected: &str,
    kind: &str,
    lines: Range,
    bytes: Bytes<usize>,
    guidance: Option<&rule_guidance::Diagnostic>,
) -> Diagnostic {
    let evidence = serde_json::json!({
        "language": expected,
        "node_kind": kind,
        "analysis": "syntax",
        "resolution": "file-local lexical bindings only"
    });
    let (message, fix) = match guidance {
        Some(text) => (text.message.clone(), text.fix.as_str()),
        None => (
            format!("Changed syntax matches review rule {id}"),
            "Review this syntax in context; runtime values, cross-file types and dynamic commands are not resolved",
        ),
    };
    diagnostic(
        id,
        Some(path),
        Some(lines),
        message,
        evidence,
        fix,
        &format!("{path}:{}:{}:{kind}", bytes.start, bytes.end),
    )
}

#[derive(Default)]
struct Bindings<'a> {
    go: Option<Go>,
    java: Option<Java>,
    types: Option<JavaTypes<'a>>,
    typescript: Option<TypeScript>,
    python: Option<Python<'a>>,
}

impl<'a> Bindings<'a> {
    fn new(check: Signal, view: &View<'a>) -> Result<Self> {
        let mut bindings = Self::default();
        match check {
            Signal::GoExit | Signal::GoUnsafe => bindings.go = Some(Go::new(view)?),
            Signal::JavaCall(JavaMethod::GarbageCollection | JavaMethod::ThreadYield) => {
                bindings.java = Some(Java::new(view)?)
            }
            Signal::FinallyExit | Signal::ThreadStop => {
                bindings.types = Some(JavaTypes::new(view)?)
            }
            Signal::ImplicitArguments => bindings.typescript = Some(TypeScript::new(view)?),
            _ => {}
        }
        Ok(bindings)
    }

    // Most defaults are literals. Only a changed constructor call requires
    // indexing the names in the enclosing scopes, at most once per file.
    fn python(&mut self, view: &View<'a>) -> Result<&Python<'a>> {
        if self.python.is_none() {
            self.python = Some(Python::with_function_targets(view, |function| {
                factory_target(view, function)
            })?);
        }
        self.python
            .as_ref()
            .context("Python binding evidence is absent")
    }

    fn go(&self) -> Result<&Go> {
        self.go.as_ref().context("Go binding evidence is absent")
    }

    fn java_types(&self) -> Result<&JavaTypes<'a>> {
        self.types.as_ref().context("Java type evidence is absent")
    }
}

fn signal<'a>(
    check: Signal,
    node: Node<'a>,
    view: &View<'a>,
    bindings: &mut Bindings<'a>,
) -> Result<Option<Bytes<usize>>> {
    let found = match check {
        Signal::JavaCall(method) => return java_call(method, node, view, bindings.java.as_ref()),
        Signal::EmptyCatch => {
            let body = node
                .child_by_field_name("body")
                .context("Missing catch block")?;
            view.children(body)?.is_empty()
        }
        Signal::FinallyExit => return finally_exit(node, view, bindings.java_types()?),
        Signal::ThreadStop => {
            if node.kind() != "method_invocation"
                || !node
                    .child_by_field_name("name")
                    .is_some_and(|name| view.text(name) == "stop")
                || !no_arguments(node, view)?
            {
                return Ok(None);
            }
            bindings.java_types()?.thread_receiver(view, node)?
        }
        Signal::BareExcept => {
            return Ok(python_calls::bare_header(view, node)?
                .map(|colon| node.start_byte()..colon.end_byte()));
        }
        Signal::GlobalInFunction => {
            view.changed(node.byte_range())
                && python_calls::scope(view, node)?.kind() == "function_definition"
        }
        Signal::NoneComparison => {
            let operands = view.children(node)?;
            let mut cursor = node.walk();
            for (index, operator) in node
                .children_by_field_name("operators", &mut cursor)
                .enumerate()
            {
                view.charge()?;
                if !matches!(operator.kind(), "==" | "!=") {
                    continue;
                }
                let Some([left, right]) = operands.get(index..=index + 1) else {
                    anyhow::bail!("Missing comparison operands");
                };
                // A chain has multiple comparisons. Only the adjacent pair
                // involving None can introduce the signal.
                let pair = left.start_byte()..right.end_byte();
                if view.changed(pair.clone())
                    && (view.unparen(*left)?.kind() == "none"
                        || view.unparen(*right)?.kind() == "none")
                {
                    return Ok(Some(pair));
                }
            }
            false
        }
        Signal::Present => true,
        Signal::MutableDefault => {
            if !matches!(node.kind(), "default_parameter" | "typed_default_parameter") {
                return Ok(None);
            }
            let value = node
                .child_by_field_name("value")
                .context("Missing parameter default")?;
            let expr = view.unparen(value)?;
            if mutable_literal(expr)
                || (expr.kind() == "call"
                    && view.changed(value.byte_range())
                    && bindings.python(view)?.call(view, expr)? == Target::Mutable)
            {
                return Ok(Some(value.byte_range()));
            }
            false
        }
        Signal::SqlFormat => sql_format(node, view)?,
        Signal::LambdaAssignment => {
            if let (Some(left), Some(right)) = (
                node.child_by_field_name("left"),
                node.child_by_field_name("right"),
            ) {
                left.kind() == "identifier" && view.unparen(right)?.kind() == "lambda"
            } else {
                false
            }
        }
        Signal::ImportName(kind) => node
            .child_by_field_name("name")
            .is_some_and(|name| name.kind() == kind),
        Signal::RelativeImport => {
            let path = node
                .child_by_field_name("path")
                .context("Go import path is absent")?;
            let value = crate::adapters::language_bindings::go_string(view.text(path))
                .context("Go import string could not be decoded")?;
            matches!(value.as_str(), "." | "..")
                || value.starts_with("./")
                || value.starts_with("../")
        }
        Signal::GoUnsafe => bindings.go()?.uses_unsafe(node),
        Signal::GoExit => bindings.go()?.calls_exit(node),
        Signal::WithStatement => {
            let body = node
                .child_by_field_name("body")
                .context("With statement body is absent")?;
            return Ok(Some(node.start_byte()..body.start_byte()));
        }
        Signal::VarDeclaration => {
            if node.kind() == "for_in_statement"
                && node
                    .child_by_field_name("kind")
                    .is_some_and(|kind| kind.kind() == "var")
            {
                let body = node
                    .child_by_field_name("body")
                    .context("For statement body is absent")?;
                return Ok(Some(node.start_byte()..body.start_byte()));
            }
            node.kind() == "variable_declaration"
        }
        Signal::ImplicitArguments => bindings
            .typescript
            .as_ref()
            .context("TypeScript binding evidence is absent")?
            .implicit_arguments(node, view)?,
        Signal::LooseEquality => {
            let operator = node
                .child_by_field_name("operator")
                .context("Missing binary operator")?;
            return Ok(matches!(operator.kind(), "==" | "!=").then(|| operator.byte_range()));
        }
        Signal::Shell(pattern) => language_shell::matches(pattern, node, view)?,
    };
    Ok(found.then(|| node.byte_range()))
}

fn java_call(
    target: JavaMethod,
    node: Node<'_>,
    view: &View<'_>,
    bindings: Option<&Java>,
) -> Result<Option<Bytes<usize>>> {
    if node.kind() != "method_invocation" {
        return Ok(None);
    }
    let Some(object) = node.child_by_field_name("object") else {
        return Ok(None);
    };
    let method = node
        .child_by_field_name("name")
        .context("Missing Java method name")?;
    let name = view.text(method);
    let owner = match (target, name) {
        (JavaMethod::ImplicitLocale, "toLowerCase" | "toUpperCase") => {
            // The receiver may be an unrelated multiline expression. Only
            // the method name and its empty argument list identify this signal.
            return Ok(no_arguments(node, view)?.then(|| method.start_byte()..node.end_byte()));
        }
        (JavaMethod::GarbageCollection, "gc") => "System",
        (JavaMethod::ThreadYield, "yield") => "Thread",
        _ => return Ok(None),
    };
    if !no_arguments(node, view)? {
        return Ok(None);
    }
    let bindings = bindings.context("Java binding evidence is absent")?;
    let object = view.unparen(object)?;
    let resolved = if name == "gc" && object.kind() == "method_invocation" {
        let Some(runtime) = object.child_by_field_name("object") else {
            return Ok(None);
        };
        object
            .child_by_field_name("name")
            .is_some_and(|m| view.text(m) == "getRuntime")
            && no_arguments(object, view)?
            && bindings.standard_owner(view, runtime, "Runtime")?
    } else {
        bindings.standard_owner(view, object, owner)?
    };
    Ok(resolved.then(|| node.byte_range()))
}

fn no_arguments(node: Node<'_>, view: &View<'_>) -> Result<bool> {
    let args = node
        .child_by_field_name("arguments")
        .context("Missing Java argument list")?;
    Ok(view.children(args)?.is_empty())
}

/// Walk out to the nearest finally or the local target of a transfer.
/// Intervening handlers can contain a throw inside this same finally.
fn finally_exit<'a>(
    node: Node<'a>,
    view: &View<'a>,
    types: &JavaTypes<'a>,
) -> Result<Option<Bytes<usize>>> {
    let kind = node.kind();
    if !matches!(
        kind,
        "return_statement" | "throw_statement" | "break_statement" | "continue_statement"
    ) {
        // The keyword can make a retained exit relevant, but has no diagnostic itself.
        return Ok(None);
    }
    let jump = matches!(kind, "break_statement" | "continue_statement");
    let label = if jump {
        view.children(node)?.first().map(|n| view.text(*n))
    } else {
        None
    };
    let mut scope = node.parent();
    while let Some(parent) = scope {
        view.charge()?;
        match parent.kind() {
            "finally_clause" => {
                let keyword = parent
                    .child(0)
                    .filter(|n| n.kind() == "finally")
                    .context("Missing finally keyword")?;
                if kind == "throw_statement" && types.caught_inside(view, node, parent)? {
                    return Ok(None);
                }
                return Ok(Some(if view.changed(keyword.byte_range()) {
                    keyword.byte_range()
                } else {
                    node.byte_range()
                }));
            }
            "lambda_expression"
            | "method_declaration"
            | "constructor_declaration"
            | "compact_constructor_declaration"
            | "class_body"
            | "interface_body"
            | "enum_body" => break,
            "for_statement" | "enhanced_for_statement" | "while_statement" | "do_statement"
                if jump && label.is_none() =>
            {
                break;
            }
            "switch_expression" if kind == "break_statement" && label.is_none() => break,
            "labeled_statement"
                if label.is_some()
                    && view.children(parent)?.first().map(|n| view.text(*n)) == label =>
            {
                break;
            }
            _ => {}
        }
        scope = parent.parent();
    }
    Ok(None)
}

/// A default may call a small file-local factory. Only a plain zero-argument
/// function with a single literal return has a result we can identify here.
/// Decorators, coroutines and generators can change what the caller receives.
fn factory_target<'a>(view: &View<'a>, function: Node<'a>) -> Result<Target> {
    if function
        .parent()
        .is_some_and(|p| p.kind() == "decorated_definition")
        || function.child(0).is_none_or(|n| n.kind() != "def")
    {
        return Ok(Target::Other);
    }
    let params = function
        .child_by_field_name("parameters")
        .context("Missing Python factory parameters")?;
    if !view.children(params)?.is_empty() {
        return Ok(Target::Other);
    }
    let body = function
        .child_by_field_name("body")
        .context("Missing Python factory body")?;
    let Some(expression) = view.single_return(body)? else {
        return Ok(Target::Other);
    };
    if !mutable_literal(expression) {
        return Ok(Target::Other);
    }
    let mut pending = vec![expression];
    while let Some(node) = pending.pop() {
        view.charge()?;
        if node.kind() == "yield" {
            return Ok(Target::Other);
        }
        pending.extend(view.children(node)?);
    }
    Ok(Target::MutableFactory)
}

fn mutable_literal(value: Node<'_>) -> bool {
    matches!(
        value.kind(),
        "list"
            | "dictionary"
            | "set"
            | "list_comprehension"
            | "dictionary_comprehension"
            | "set_comprehension"
    )
}

fn sql_format(node: Node<'_>, view: &View<'_>) -> Result<bool> {
    let Some(function) = node.child_by_field_name("function") else {
        return Ok(false);
    };
    let name = if function.kind() == "attribute" {
        function.child_by_field_name("attribute")
    } else {
        Some(function)
    };
    if !name.is_some_and(|name| matches!(view.text(name), "execute" | "executemany")) {
        return Ok(false);
    }
    let Some(arguments) = node.child_by_field_name("arguments") else {
        return Ok(false);
    };
    let Some(argument) = view.children(arguments)?.first().copied() else {
        return Ok(false);
    };
    // Changing a later bound parameter does not change the query operation.
    if !view.changed(function.start_byte()..argument.end_byte()) {
        return Ok(false);
    }
    let argument = view.unparen(argument)?;
    Ok(match argument.kind() {
        "binary_operator" => argument
            .child_by_field_name("operator")
            .is_some_and(|operator| operator.kind() == "%"),
        "call" => argument
            .child_by_field_name("function")
            .is_some_and(|function| {
                function.kind() == "attribute"
                    && function
                        .child_by_field_name("attribute")
                        .is_some_and(|name| view.text(name) == "format")
            }),
        "string" | "concatenated_string" => {
            let mut pending = vec![argument];
            let mut interpolated = false;
            while let Some(part) = pending.pop() {
                view.charge()?;
                interpolated |= part.kind() == "interpolation";
                pending.extend(view.children(part)?);
            }
            interpolated
        }
        _ => false,
    })
}

#[cfg(test)]
#[path = "language_syntax_tests.rs"]
mod tests;
