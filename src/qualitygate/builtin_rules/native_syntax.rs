//! Bounded C/C++ syntax review. No name resolution or preprocessing is implied.
use crate::adapters::{
    diagnostic_budget::BuiltinResult,
    parallel,
    syntax::{
        self,
        review::{self, MacroDefinition, NativeFacts, NativeKind, NativeSite, NativeTarget},
    },
};
use crate::report_evidence::report::diagnostic;
use crate::{
    config::RuleSetting,
    domain::Diagnostic,
    snapshot::{Change, Snapshot},
};
use anyhow::{Context, Result, ensure};
use globset::{Glob, GlobSetBuilder};
use std::{
    ops::ControlFlow,
    time::{Duration, Instant},
};
use tree_sitter::{Node, ParseOptions, Parser, Tree};

const MAX_BYTES: usize = review::MAX_BYTES;
const MAX_NODES: usize = review::MAX_WORK;

fn target_for(id: &str) -> Result<NativeTarget> {
    use NativeTarget::*;
    Ok(match id {
        "c-no-goto" => Goto,
        "c-no-atoi" => Conversion,
        "c-no-process-launch" => Launch,
        "cpp-no-reinterpret-cast" => ReinterpretCast,
        "cpp-no-const-cast" => ConstCast,
        "cpp-no-delete-this" => DeleteThis,
        "cpp-prefer-make-smart-pointer" => SmartPointer,
        "cpp-use-nullptr" => NullMacro,
        "cpp-no-macro-constant" => ObjectMacro,
        "cpp-no-using-namespace-in-header" => UsingNamespace,
        _ => anyhow::bail!("Unsupported native syntax rule: {id}"),
    })
}

pub(crate) fn evaluate(
    result: &mut BuiltinResult,
    setting: &RuleSetting,
    snapshot: &Snapshot,
    cache: Option<&syntax::Cache>,
) -> Result<()> {
    let target = target_for(&result.id)?;
    let languages: Vec<String> = serde_json::from_value(
        setting
            .parameters
            .get("languages")
            .context("Native syntax requires a fixed language scope")?
            .clone(),
    )?;
    let expected = if result.id.starts_with("c-") {
        vec!["c", "cpp"]
    } else {
        vec!["cpp"]
    };
    ensure!(
        languages == expected,
        "Native syntax requires languages: {expected:?}"
    );
    let paths: Vec<String> = setting
        .parameters
        .get("paths")
        .map(|value| serde_json::from_value(value.clone()))
        .transpose()?
        .unwrap_or_default();
    let mut filter = GlobSetBuilder::new();
    for path in paths {
        filter.add(Glob::new(&path)?);
    }
    let filter = filter.build()?;
    let mut sources = Vec::new();
    for (path, change) in &snapshot.changes {
        result.check_deadline()?;
        if change.kind == "deleted"
            || change.added_lines.is_empty()
            || !snapshot.includes(path)
            || (!filter.is_empty() && !filter.is_match(path))
        {
            continue;
        }
        let extension = path.rsplit('.').next().unwrap_or("");
        if result.id == "cpp-no-using-namespace-in-header"
            && !matches!(extension, "h" | "hh" | "hpp" | "hxx")
        {
            continue;
        }
        let language = match extension {
            "c" => "c",
            "h" | "cc" | "cpp" | "cxx" | "hh" | "hpp" | "hxx" => "cpp",
            _ => continue,
        };
        if !languages.iter().any(|item| item == language) {
            continue;
        }
        let file = snapshot
            .files
            .get(path)
            .with_context(|| format!("Changed native file is absent from snapshot: {path}"))?;
        sources.push(NativeInput {
            path,
            language,
            bytes: &file.bytes,
            change,
        });
    }
    let batches = parallel::map_sources(
        &sources,
        result.deadline(),
        |source| source.bytes.len(),
        |source| inspect(result, source, target, cache),
    )?;
    for batch in batches {
        result.matched_entities += batch.len();
        result.diagnostics.extend(batch);
    }
    result
        .metadata
        .insert("analysis".into(), serde_json::json!("native-syntax"));
    Ok(())
}

struct NativeInput<'a> {
    path: &'a str,
    language: &'static str,
    bytes: &'a [u8],
    change: &'a Change,
}

fn inspect(
    result: &BuiltinResult,
    input: &NativeInput<'_>,
    target: NativeTarget,
    cache: Option<&syntax::Cache>,
) -> Result<Vec<Diagnostic>> {
    let NativeInput {
        path,
        language,
        bytes,
        change,
    } = *input;
    let mut findings = Vec::new();
    ensure!(
        bytes.len() <= MAX_BYTES,
        "Native source exceeds 4 MiB: {path}"
    );
    let source = std::str::from_utf8(bytes)
        .with_context(|| format!("Native source is not UTF-8: {path}"))?;
    let deadline = result
        .deadline()
        .min(Instant::now() + Duration::from_secs(2));
    let facts = syntax::native_facts(
        cache,
        path,
        language,
        bytes,
        &change.added_lines,
        deadline,
        || {
            let (parsed, comments) = native_tree(cache, path, language, source, deadline)?;
            select_sites(&parsed, bytes, &change.added_lines, comments, deadline)
        },
    )
    .with_context(|| format!("Native syntax evidence incomplete: {path}"))?;
    let group = &facts.groups[target as usize];
    // Each rule pays for the whole traversal and only its own selection.
    let mut visited = facts.visited + group.token_steps;
    ensure!(
        visited <= MAX_NODES,
        "Native syntax exceeds {MAX_NODES} nodes"
    );
    for site in &group.sites {
        ensure!(
            Instant::now() < deadline,
            "Native syntax traversal exceeded its budget: {path}"
        );
        if let Some(definition) = &site.definition {
            // Expansion parses are private to the macro rule. A nonnumeric
            // replacement incurs no changed-token work.
            let value = std::str::from_utf8(&bytes[definition.value.clone()])?;
            if !numeric_macro(value, deadline, &mut visited)? {
                continue;
            }
            visited += definition.token_steps;
            ensure!(
                visited <= MAX_NODES,
                "Native syntax exceeds {MAX_NODES} nodes"
            );
            if !definition.changed {
                continue;
            }
        }
        let finding = diagnostic(
            &result.id,
            Some(path),
            Some(site.lines.clone()),
            format!("Changed C/C++ syntax matches review rule {}", result.id),
            serde_json::json!({"language":language,"node_kind":site.kind,"analysis":"syntax","symbol_resolution":false}),
            "Review the syntax in context; types, macro expansion and symbol ownership are not resolved",
            &format!(
                "{path}:{}:{}:{}",
                site.anchor.start, site.anchor.end, site.anchor_kind
            ),
        );
        result.push_buffered(&mut findings, finding)?;
    }
    ensure!(
        Instant::now() < deadline,
        "Native syntax traversal exceeded its budget: {path}"
    );
    Ok(findings)
}

/// Consecutive, unescaped // lines are independent extra tokens at file scope.
/// Retain both ends so the grammar can prove their context. A string, block
/// comment or directive can contain identical-looking lines.
struct CommentRun {
    first: usize,
    interior: std::ops::Range<usize>,
    end: usize,
    omitted: usize,
}

impl CommentRun {
    fn longest(source: &str, deadline: Instant) -> Result<Option<Self>> {
        // Avoid a second buffer for ordinary short comments. Consider just
        // one run, so checking its syntax boundaries cannot become quadratic.
        const MIN_LINES: usize = 128;
        if source.len() < 3 * MIN_LINES - 1 {
            return Ok(None);
        }
        let mut best: Option<Self> = None;
        let (mut first, mut interior, mut count, mut offset) = (0, 0, 0, 0);
        for line in source.split('\n') {
            ensure!(
                Instant::now() < deadline,
                "Native syntax parsing exceeded its budget"
            );
            let end = offset + line.len();
            let line = line.strip_suffix('\r').unwrap_or(line);
            if line.starts_with("//")
                && !line.as_bytes().contains(&b'\\')
                && !line.as_bytes().contains(&0)
                && !line.as_bytes().contains(&b'\r')
                && !line.ends_with("??/")
            {
                if count == 0 {
                    first = offset;
                    interior = end + 1;
                }
                count += 1;
                if count >= MIN_LINES && best.as_ref().is_none_or(|run| count - 2 > run.omitted) {
                    best = Some(Self {
                        first,
                        interior: interior..offset,
                        end,
                        omitted: count - 2,
                    });
                }
            } else {
                count = 0;
            }
            offset = end + 1;
        }
        Ok(best)
    }

    fn at_file_scope(&self, root: Node<'_>) -> bool {
        let Some(first) = root.descendant_for_byte_range(self.first, self.first + 2) else {
            return false;
        };
        let Some(last) = first.next_sibling() else {
            return false;
        };
        first.parent() == Some(root)
            && first.kind() == "comment"
            && first.is_extra()
            && first.byte_range() == (self.first..self.interior.start - 1)
            && last.kind() == "comment"
            && last.is_extra()
            && last.byte_range() == (self.interior.end..self.end)
    }
}

fn native_tree(
    cache: Option<&syntax::Cache>,
    path: &str,
    language: &'static str,
    source: &str,
    deadline: Instant,
) -> Result<(review::Parsed, usize)> {
    let bytes = source.as_bytes();
    let review = |input: &[u8]| {
        syntax::review_tree(cache, path, language, input, deadline, || {
            parse(input, language, deadline)
        })
    };
    if let Some(run) = CommentRun::longest(source, deadline)? {
        // Preserve every offset and line break. The shared tree key always
        // identifies the actual parser input. Facts use the original key.
        let mut projected = bytes.to_vec();
        for byte in &mut projected[run.interior.clone()] {
            if *byte != b'\n' {
                *byte = b' ';
            }
        }
        if let Ok(parsed) = review(&projected)
            && run.at_file_scope(parsed.tree.root_node())
        {
            return Ok((parsed, run.omitted));
        }
        // A projection is speculative. Only an ordinary complete parse may
        // decide an ambiguous case, within the same absolute deadline.
    }
    Ok((review(bytes)?, 0))
}

fn select_sites(
    parsed: &review::Parsed,
    bytes: &[u8],
    lines: &std::collections::BTreeSet<usize>,
    comments: usize,
    deadline: Instant,
) -> Result<NativeFacts> {
    let positions = parsed.native_positions(deadline)?;
    let mut facts = NativeFacts {
        visited: positions.visited + comments,
        ..Default::default()
    };
    ensure!(
        facts.visited <= MAX_NODES,
        "Native syntax exceeds {MAX_NODES} nodes"
    );
    let mut cursor = parsed.tree.walk();
    // Each syntax form has exactly one group. Visiting each group in
    // preorder preserves diagnostic order even for nested calls.
    for kind in NativeKind::ALL {
        for &index in positions.for_kind(kind) {
            ensure!(
                Instant::now() < deadline,
                "Native syntax selection exceeded its budget"
            );
            cursor.goto_descendant(index);
            let node = cursor.node();
            ensure!(
                cursor.descendant_index() == index && NativeKind::of(node.kind()) == Some(kind),
                "Native syntax position mismatch"
            );
            let Some((target, focus)) = candidate_focus(kind, node, bytes) else {
                continue;
            };
            let group = &mut facts.groups[target as usize];
            if facts.visited + group.token_steps > MAX_NODES {
                continue;
            }
            let is_macro = target == NativeTarget::ObjectMacro;
            let mut visits = if is_macro {
                0
            } else {
                facts.visited + group.token_steps
            };
            let selected = changed_focus(focus, lines, deadline, &mut visits);
            if !is_macro {
                group.token_steps = visits - facts.visited;
                // Record an exhausted group even if this file was requested
                // by another rule. No consumer can emit a partial selection.
                // Only the node limit advances visits past MAX_NODES.
                if visits > MAX_NODES {
                    continue;
                }
            }
            let (changed, evidence) = selected?;
            let definition = if is_macro {
                Some(MacroDefinition {
                    value: node
                        .child_by_field_name("value")
                        .context("Missing macro value")?
                        .byte_range(),
                    token_steps: visits,
                    changed,
                })
            } else if changed {
                None
            } else {
                continue;
            };
            group.sites.push(NativeSite {
                anchor: node.byte_range(),
                anchor_kind: node.kind(),
                lines: review::lines(evidence),
                kind: evidence.kind(),
                definition,
            });
        }
    }
    Ok(facts)
}

fn changed_focus<'tree>(
    focus: Node<'tree>,
    lines: &std::collections::BTreeSet<usize>,
    deadline: Instant,
    visited: &mut usize,
) -> Result<(bool, Node<'tree>)> {
    let changed = changed_token(focus, lines, deadline, visited)?;
    if focus.kind() != "init_declarator" {
        return Ok((changed, focus));
    }
    // A shared type edit applies to every pointer, an initializer edit
    // only to the declarator that owns that allocation.
    let declaration = focus.parent().context("Missing declaration")?;
    let ty = declaration
        .child_by_field_name("type")
        .context("Missing pointer type")?;
    Ok((
        changed || changed_token(ty, lines, deadline, visited)?,
        declaration,
    ))
}

fn parse(bytes: &[u8], language: &str, deadline: Instant) -> Result<Tree> {
    ensure!(bytes.len() <= MAX_BYTES, "Native source exceeds 4 MiB");
    ensure!(
        Instant::now() < deadline,
        "Native syntax parsing exceeded its budget"
    );
    let mut parser = Parser::new();
    parser.set_language(&match language {
        "c" => tree_sitter_c::LANGUAGE.into(),
        _ => tree_sitter_cpp::LANGUAGE.into(),
    })?;
    let mut progress = |_: &tree_sitter::ParseState| {
        if Instant::now() >= deadline {
            ControlFlow::Break(())
        } else {
            ControlFlow::Continue(())
        }
    };
    let tree = parser
        .parse_with_options(
            &mut |offset, _| &bytes[offset..],
            None,
            Some(ParseOptions::new().progress_callback(&mut progress)),
        )
        .context("Native syntax parsing exceeded its budget")?;
    ensure!(
        Instant::now() < deadline,
        "Native syntax parsing exceeded its budget"
    );
    ensure!(
        !tree.root_node().has_error(),
        "Native source could not be parsed completely"
    );
    Ok(tree)
}

fn text<'a>(node: Node<'_>, bytes: &'a [u8]) -> &'a str {
    std::str::from_utf8(&bytes[node.byte_range()])
        .expect("syntax node boundaries preserve validated UTF-8")
}

fn candidate_focus<'tree>(
    kind: NativeKind,
    node: Node<'tree>,
    bytes: &[u8],
) -> Option<(NativeTarget, Node<'tree>)> {
    use NativeTarget::*;
    let target = match kind {
        NativeKind::CallOrCast => {
            let function = native_callee(node)?;
            if function.kind() == "template_function" {
                match text(function.child_by_field_name("name")?, bytes) {
                    "reinterpret_cast" => ReinterpretCast,
                    "const_cast" => ConstCast,
                    _ => return None,
                }
            } else {
                match call_name(function, bytes)? {
                    "atoi" | "atol" | "atoll" | "atof" => Conversion,
                    "system" | "popen" | "execl" | "execlp" | "execle" | "execv" | "execve"
                    | "execvp" | "execvpe" | "WinExec" | "CreateProcess" | "CreateProcessA"
                    | "CreateProcessW" | "ShellExecute" | "ShellExecuteA" | "ShellExecuteW" => {
                        Launch
                    }
                    _ => return None,
                }
            }
        }
        NativeKind::Goto => Goto,
        NativeKind::Delete if unwrap_parentheses(first_named(node)?).kind() == "this" => DeleteThis,
        NativeKind::New => return Some((SmartPointer, smart_constructor(node, bytes)?)),
        NativeKind::Null if text(node, bytes) == "NULL" => NullMacro,
        NativeKind::Using
            if node
                .children(&mut node.walk())
                .any(|c| c.kind() == "namespace") =>
        {
            UsingNamespace
        }
        NativeKind::Macro if node.child_by_field_name("value").is_some() => ObjectMacro,
        _ => return None,
    };
    Some((target, node))
}

fn first_named(node: Node<'_>) -> Option<Node<'_>> {
    let mut cursor = node.walk();
    node.named_children(&mut cursor)
        .find(|child| !child.is_extra())
}

fn unwrap_parentheses(mut node: Node<'_>) -> Node<'_> {
    // Node depth is bounded by the traversal budget; each step reduces depth.
    while node.kind() == "parenthesized_expression" {
        let Some(child) = first_named(node) else {
            break;
        };
        node = child;
    }
    node
}

fn without_global_scope(mut node: Node<'_>) -> Node<'_> {
    while node.kind() == "qualified_identifier" && node.child_by_field_name("scope").is_none() {
        let Some(name) = node.child_by_field_name("name") else {
            break;
        };
        node = name;
    }
    node
}

fn native_callee(node: Node<'_>) -> Option<Node<'_>> {
    if node.kind() == "call_expression" {
        return node.child_by_field_name("function");
    }
    // The C++ grammar can parse (std::atoi)(s) as a cast. Only a bare
    // qualified name followed by a parenthesized operand is ambiguous.
    if node.kind() != "cast_expression"
        || node.child_by_field_name("value")?.kind() != "parenthesized_expression"
    {
        return None;
    }
    let descriptor = node.child_by_field_name("type")?;
    let name = descriptor.child_by_field_name("type")?;
    if name.kind() != "qualified_identifier"
        || descriptor.start_byte() != name.start_byte()
        || descriptor.end_byte() != name.end_byte()
    {
        return None;
    }
    Some(name)
}

fn call_name<'a>(node: Node<'_>, bytes: &'a [u8]) -> Option<&'a str> {
    let node = without_global_scope(unwrap_parentheses(node));
    if matches!(node.kind(), "identifier" | "type_identifier") {
        return Some(text(node, bytes));
    }
    if node.kind() == "qualified_identifier" {
        let scope = node.child_by_field_name("scope")?;
        let name = node.child_by_field_name("name")?;
        if text(scope, bytes) == "std" && matches!(name.kind(), "identifier" | "type_identifier") {
            return Some(text(name, bytes));
        }
    }
    None
}

fn smart_type(node: Node<'_>, bytes: &[u8]) -> bool {
    let node = without_global_scope(node);
    if node.kind() != "qualified_identifier" {
        return false;
    }
    let Some(scope) = node.child_by_field_name("scope") else {
        return false;
    };
    let Some(name) = node.child_by_field_name("name") else {
        return false;
    };
    text(scope, bytes) == "std"
        && matches!(name.kind(), "template_type" | "template_function")
        && name
            .child_by_field_name("name")
            .is_some_and(|name| matches!(text(name, bytes), "unique_ptr" | "shared_ptr"))
}

fn changed_token(
    node: Node<'_>,
    lines: &std::collections::BTreeSet<usize>,
    deadline: Instant,
    visited: &mut usize,
) -> Result<bool> {
    let mut cursor = node.walk();
    loop {
        ensure!(
            Instant::now() < deadline,
            "Native syntax selection exceeded its budget"
        );
        *visited += 1;
        ensure!(
            *visited <= MAX_NODES,
            "Native syntax exceeds {MAX_NODES} nodes"
        );
        let current = cursor.node();
        // Charge the node before pruning. Its descendants cannot contain
        // changed tokens if their enclosing source span misses every edit.
        let span = review::lines(current);
        if current.kind() != "comment"
            && span.start_line <= span.end_line
            && lines
                .range(span.start_line..=span.end_line)
                .next()
                .is_some()
        {
            if cursor.goto_first_child() {
                continue;
            }
            return Ok(true);
        }
        loop {
            if cursor.goto_next_sibling() {
                break;
            }
            if !cursor.goto_parent() {
                return Ok(false);
            }
        }
    }
}

fn smart_constructor<'tree>(mut allocation: Node<'tree>, bytes: &[u8]) -> Option<Node<'tree>> {
    let mut arguments = allocation.parent()?;
    while arguments.kind() == "parenthesized_expression" {
        allocation = arguments;
        arguments = arguments.parent()?;
    }
    // In the shared_ptr aliasing overload, a later argument supplies the
    // stored pointer and ownership follows the first argument.
    if !matches!(arguments.kind(), "argument_list" | "initializer_list")
        || first_named(arguments)? != allocation
    {
        return None;
    }
    let owner = arguments.parent()?;
    let ty = match owner.kind() {
        "call_expression" => owner.child_by_field_name("function")?,
        "compound_literal_expression" => owner.child_by_field_name("type")?,
        "init_declarator" => owner.parent()?.child_by_field_name("type")?,
        _ => return None,
    };
    smart_type(ty, bytes).then_some(owner)
}

fn numeric_macro(value: &str, deadline: Instant, visited: &mut usize) -> Result<bool> {
    // Parse the replacement as an expression, rather than guessing literals with regex.
    // Nonexpression macros are simply outside this rule's numeric-literal scope.
    let source = format!("auto value = {value}\n;");
    let mut parser = Parser::new();
    parser.set_language(&tree_sitter_cpp::LANGUAGE.into())?;
    ensure!(
        Instant::now() < deadline,
        "Native macro parsing exceeded its budget"
    );
    let mut progress = |_: &tree_sitter::ParseState| {
        if Instant::now() >= deadline {
            ControlFlow::Break(())
        } else {
            ControlFlow::Continue(())
        }
    };
    let tree = parser
        .parse_with_options(
            &mut |offset, _| &source.as_bytes()[offset..],
            None,
            Some(ParseOptions::new().progress_callback(&mut progress)),
        )
        .context("Native macro parsing exceeded its budget")?;
    ensure!(
        Instant::now() < deadline,
        "Native macro parsing exceeded its budget"
    );
    // Replacement expressions are a second syntax tree; charge them against
    // the same file-wide node budget before classifying the literal.
    let mut budget_cursor = tree.walk();
    loop {
        ensure!(
            Instant::now() < deadline,
            "Native macro traversal exceeded its budget"
        );
        *visited += 1;
        ensure!(
            *visited <= MAX_NODES,
            "Native syntax exceeds {MAX_NODES} nodes"
        );
        if budget_cursor.goto_first_child() {
            continue;
        }
        loop {
            if budget_cursor.goto_next_sibling() {
                break;
            }
            if !budget_cursor.goto_parent() {
                break;
            }
        }
        if budget_cursor.node() == tree.root_node() {
            break;
        }
    }
    if tree.root_node().has_error() {
        return Ok(false);
    }
    let mut cursor = tree.root_node().walk();
    if tree
        .root_node()
        .named_children(&mut cursor)
        .filter(|child| !child.is_extra())
        .count()
        != 1
    {
        return Ok(false);
    }
    let Some(declaration) = first_named(tree.root_node()) else {
        return Ok(false);
    };
    let mut cursor = declaration.walk();
    if declaration
        .children_by_field_name("declarator", &mut cursor)
        .count()
        != 1
    {
        return Ok(false);
    }
    let Some(initializer) = declaration.child_by_field_name("declarator") else {
        return Ok(false);
    };
    let Some(mut value) = initializer.child_by_field_name("value") else {
        return Ok(false);
    };
    loop {
        ensure!(
            Instant::now() < deadline,
            "Native macro traversal exceeded its budget"
        );
        value = unwrap_parentheses(value);
        if value.kind() == "number_literal" {
            return Ok(true);
        }
        if value.kind() != "unary_expression" {
            return Ok(false);
        }
        if !value
            .child_by_field_name("operator")
            .is_some_and(|op| matches!(text(op, source.as_bytes()), "+" | "-"))
        {
            return Ok(false);
        }
        let Some(argument) = value.child_by_field_name("argument") else {
            return Ok(false);
        };
        value = argument;
    }
}

#[cfg(test)]
#[path = "native_syntax_tests.rs"]
mod tests;
