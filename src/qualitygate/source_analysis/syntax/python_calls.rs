//! Python call targets from explicit imports, simple aliases and lexical scopes.
//! A function's defaults are evaluated outside its body, in the enclosing scope.
use super::review::{MAX_WORK, View};
use anyhow::{Context, Result};
use std::{
    collections::{BTreeMap, BTreeSet},
    time::Instant,
};
use tree_sitter::{Node, Tree};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Target {
    Builtins,
    Os,
    Path,
    Timer,
    Print,
    Sleep,
    PathOperation,
    Evaluate,
    Mutable,
    MutableFactory,
    Other,
}

impl Target {
    fn module(name: &str) -> Self {
        match name {
            "builtins" => Self::Builtins,
            "os" => Self::Os,
            "os.path" => Self::Path,
            "time" | "asyncio" => Self::Timer,
            _ => Self::Other,
        }
    }

    fn member(self, name: &str) -> Self {
        match (self, name) {
            (Self::Builtins, "print") => Self::Print,
            (Self::Builtins, "eval" | "exec") => Self::Evaluate,
            (Self::Builtins, "list" | "dict" | "set") => Self::Mutable,
            (Self::Os, "path") => Self::Path,
            (Self::Timer, "sleep") => Self::Sleep,
            (
                Self::Path,
                "join" | "exists" | "isfile" | "isdir" | "dirname" | "basename" | "abspath"
                | "normpath" | "splitext" | "split" | "splitdrive" | "relpath" | "realpath"
                | "expanduser" | "expandvars" | "samefile" | "getsize" | "getatime" | "getmtime"
                | "getctime",
            ) => Self::PathOperation,
            _ => Self::Other,
        }
    }

    // Preserve conventional unqualified calls in fragments without an import.
    fn unbound(name: &str) -> Self {
        match name {
            "sleep" | "usleep" | "nanosleep" => Self::Sleep,
            "builtins" | "os" | "time" | "asyncio" => Self::module(name),
            _ => Self::Builtins.member(name),
        }
    }
}

/// The clause body is independent of the bare header. Both Python checks
/// report the same header when it spans more than one line.
pub(crate) fn bare_header<'a>(view: &View<'a>, node: Node<'a>) -> Result<Option<Node<'a>>> {
    if node.child_by_field_name("value").is_some() {
        return Ok(None);
    }
    for child in node.children(&mut node.walk()) {
        view.charge()?;
        if child.kind() == ":" {
            return Ok(Some(child));
        }
    }
    anyhow::bail!("Missing Python exception handler colon")
}

pub(crate) const KINDS: &[&str] = &[
    "call",
    "default_parameter",
    "typed_default_parameter",
    "function_definition",
    "lambda",
    "class_definition",
    "import_statement",
    "import_from_statement",
    "assignment",
    "augmented_assignment",
    "named_expression",
    "for_statement",
    "for_in_clause",
    "as_pattern",
    "case_pattern",
    "global_statement",
    "nonlocal_statement",
];

const COMPREHENSIONS: &[&str] = &[
    "list_comprehension",
    "dictionary_comprehension",
    "set_comprehension",
    "generator_expression",
];

/// Top-level statements execute in order. Finish the entire statement that
/// contains the last edit, even for multiline calls and nested suites. A
/// changed deferred body may read globals from the end of the module, so it
/// needs bindings through EOF. A partial view must stay local to this diff.
pub(crate) fn edited_view<'a>(
    tree: &'a Tree,
    bytes: &'a [u8],
    lines: &BTreeSet<usize>,
    deadline: Instant,
) -> Result<View<'a>> {
    let last = *lines.last().context("Missing changed Python lines")?;
    // A full walk charges both visiting and matching most nodes.
    if tree.root_node().descendant_count() > MAX_WORK / 2 && lines.len() <= 64 {
        return linked_statements(tree, bytes, lines, deadline);
    }
    let mut deferred = false;
    View::scan_until(tree, bytes, lines, deadline, 0, KINDS, |node, cursor| {
        if deferred {
            return false;
        }
        let start = node.start_position().row + 1;
        if start > last && cursor.depth() == 1 {
            return true;
        }
        deferred = touches_deferred(node, lines);
        false
    })
}

fn touches_deferred(node: Node<'_>, lines: &BTreeSet<usize>) -> bool {
    matches!(
        node.kind(),
        "function_definition" | "lambda" | "generator_expression"
    ) && lines
        .range(node.start_position().row + 1..=node.end_position().row + 1)
        .next()
        .is_some()
}

/// Every file-local definition of a name contains its exact source spelling.
/// Include whole statements, even when a hit is only a comment or part of a
/// longer word. Only syntax and lexical scope can decide what the name means.
fn include_definitions<'a>(
    view: &View<'a>,
    root: Node<'a>,
    mut source: &str,
    name: &str,
    selected: &BTreeMap<usize, Vec<Node<'a>>>,
    pending: &mut BTreeMap<usize, Node<'a>>,
) -> Result<()> {
    // Charge each search by input size as well as each statement visited.
    view.charge_steps(source.len().div_ceil(128))?;
    let mut offset = 0;
    while let Some(relative) = source.find(name) {
        view.charge()?;
        let statement = root
            .first_child_for_byte(offset + relative)
            .context("Missing Python statement for name")?;
        let start = statement.start_byte();
        if !selected.contains_key(&start) {
            pending.insert(start, statement);
        }
        let end = statement.end_byte();
        anyhow::ensure!(end > offset, "Python statement search did not advance");
        source = source
            .get(end - offset..)
            .context("Invalid Python statement boundary")?;
        offset = end;
    }
    Ok(())
}

/// A few changed rows in a module larger than the traversal budget can be
/// near EOF, or inside a deferred body. Follow the names used in call targets
/// and alias values to a fixed point. Never cache a diff-specific selection.
fn linked_statements<'a>(
    tree: &'a Tree,
    bytes: &'a [u8],
    lines: &BTreeSet<usize>,
    deadline: Instant,
) -> Result<View<'a>> {
    let mut view = View::for_bindings(bytes, deadline);
    let mut pending = BTreeMap::new();
    for line in lines {
        view.charge()?;
        let row = line.checked_sub(1).context("Missing Python source row")?;
        let mut cursor = tree.walk();
        if cursor
            .goto_first_child_for_point(tree_sitter::Point { row, column: 0 })
            .is_none()
        {
            continue;
        }
        while cursor.node().start_position().row <= row {
            view.charge()?;
            let node = cursor.node();
            pending.insert(node.start_byte(), node);
            if !cursor.goto_next_sibling() {
                break;
            }
        }
    }

    let mut limit = pending.last_key_value().map_or(0, |(_, n)| n.end_byte());
    let source = std::str::from_utf8(bytes)?;
    let mut selected = BTreeMap::new();
    let mut searched = BTreeSet::new();
    let mut edited = true;
    while !pending.is_empty() {
        let mut names = BTreeSet::new();
        for (start, statement) in std::mem::take(&mut pending) {
            view.append_from(statement, lines, KINDS, |node, _| {
                // Check before filtering. A generator is a scope boundary
                // even though it is not itself a call or binding candidate.
                if edited && limit < bytes.len() && touches_deferred(node, lines) {
                    limit = bytes.len();
                }
                false
            })?;
            for &node in &view.nodes {
                view.charge()?;
                let expression = match node.kind() {
                    "call" if edited => node.child_by_field_name("function"),
                    "assignment" | "named_expression" => Some(node),
                    _ => None,
                };
                if let Some(expr) = expression
                    && let Some((root, _)) = Python::reference(&view, expr)?
                    && searched.insert(view.text(root))
                {
                    names.insert(view.text(root));
                }
            }
            selected.insert(start, std::mem::take(&mut view.nodes));
        }
        edited = false;
        for name in names {
            include_definitions(
                &view,
                tree.root_node(),
                &source[..limit],
                name,
                &selected,
                &mut pending,
            )?;
        }
    }
    view.nodes = selected.into_values().flatten().collect();
    Ok(view)
}

#[derive(Default)]
pub(crate) struct Python<'a> {
    // Source position distinguishes a module binding from a later reassignment.
    symbols: BTreeMap<(&'a str, usize), BTreeMap<usize, Target>>,
    redirects: BTreeMap<(&'a str, usize), bool>,
}

fn scope<'a>(view: &View<'a>, mut child: Node<'a>) -> Result<Node<'a>> {
    while let Some(parent) = child.parent() {
        view.charge()?;
        match parent.kind() {
            "module" => return Ok(parent),
            "function_definition" | "class_definition" | "lambda"
                if parent.child_by_field_name("body") == Some(child) =>
            {
                return Ok(parent);
            }
            // The first iterable is evaluated before entering the comprehension.
            kind if COMPREHENSIONS.contains(&kind)
                && (child.kind() != "for_in_clause"
                    || view
                        .children(parent)?
                        .into_iter()
                        .find(|c| c.kind() == "for_in_clause")
                        != Some(child)) =>
            {
                return Ok(parent);
            }
            _ => {}
        }
        child = parent;
    }
    anyhow::bail!("Python name is missing a containing scope")
}

/// The outer environment is ready before a deferred body runs. Module
/// statements and class suites run in their enclosing evaluation order.
fn evaluation_group<'a>(view: &View<'a>, mut owner: Node<'a>) -> Result<usize> {
    loop {
        match owner.kind() {
            "module" => return Ok(0),
            "function_definition" | "lambda" | "generator_expression" => {
                return Ok(owner.start_byte() + 1);
            }
            _ => owner = scope(view, owner)?,
        }
    }
}

struct Alias<'a> {
    name: &'a str,
    owner: Node<'a>,
    from: usize,
    value: Node<'a>,
}

impl<'a> Python<'a> {
    pub(crate) fn new(view: &View<'a>) -> Result<Self> {
        Self::with_function_targets(view, |_| Ok(Target::Other))
    }

    pub(crate) fn with_function_targets(
        view: &View<'a>,
        classify: impl Fn(Node<'a>) -> Result<Target>,
    ) -> Result<Self> {
        let mut index = Self::default();
        let mut aliases = BTreeMap::<usize, Vec<Alias<'a>>>::new();
        for &node in &view.nodes {
            view.charge()?;
            match node.kind() {
                "import_statement" | "import_from_statement" => index.import(view, node)?,
                "global_statement" | "nonlocal_statement" => {
                    let owner = scope(view, node)?;
                    for name in view.children(node)? {
                        index.redirects.insert(
                            (view.text(name), owner.id()),
                            node.kind() == "global_statement",
                        );
                    }
                }
                "function_definition" | "class_definition" | "lambda" => {
                    if let Some(name) = node.child_by_field_name("name") {
                        // A class body still sees the previous outer value.
                        index.bind(
                            view.text(name),
                            scope(view, node)?,
                            node.end_byte(),
                            if node.kind() == "function_definition" {
                                classify(node)?
                            } else {
                                Target::Other
                            },
                        );
                    }
                    if let Some(params) = node.child_by_field_name("parameters") {
                        index.pattern(view, params, node, 0)?;
                    }
                }
                "assignment" | "augmented_assignment" | "named_expression" => {
                    let Some(left) = node
                        .child_by_field_name("left")
                        .or_else(|| node.child_by_field_name("name"))
                    else {
                        continue;
                    };
                    let mut owner = scope(view, node)?;
                    // A bare annotation creates no module or class value. A
                    // function still treats an annotated name as local without
                    // overwriting a value already assigned to that local.
                    if node.kind() == "assignment"
                        && node.child_by_field_name("right").is_none()
                        && node.child_by_field_name("type").is_some()
                    {
                        if owner.kind() == "function_definition" && left.kind() == "identifier" {
                            index
                                .symbols
                                .entry((view.text(left), owner.id()))
                                .or_default();
                        }
                        continue;
                    }
                    if node.kind() == "named_expression" {
                        while COMPREHENSIONS.contains(&owner.kind()) {
                            owner = scope(view, owner)?;
                        }
                    }
                    if left.kind() != "identifier" || node.kind() == "augmented_assignment" {
                        index.pattern(view, left, owner, node.end_byte())?;
                        continue;
                    }
                    let name = view.text(left);
                    let from = node.end_byte();
                    // Reserve even later local names before resolving any alias.
                    index.bind(name, owner, from, Target::Other);
                    if let Some(value) = node
                        .child_by_field_name("right")
                        .or_else(|| node.child_by_field_name("value"))
                        && matches!(
                            value.kind(),
                            "identifier"
                                | "attribute"
                                | "parenthesized_expression"
                                | "assignment"
                                | "named_expression"
                        )
                    {
                        aliases
                            .entry(evaluation_group(view, owner)?)
                            .or_default()
                            .push(Alias {
                                name,
                                owner,
                                from,
                                value,
                            });
                    }
                }
                "for_statement" | "for_in_clause" => {
                    if let Some(left) = node.child_by_field_name("left") {
                        let (owner, from) = if node.kind() == "for_in_clause" {
                            (node.parent().context("Missing comprehension")?, 0)
                        } else {
                            (
                                scope(view, node)?,
                                node.child_by_field_name("body")
                                    .map_or(left.end_byte(), |b| b.start_byte()),
                            )
                        };
                        index.pattern(view, left, owner, from)?;
                    }
                }
                "as_pattern" => {
                    let children = view.children(node)?;
                    if let Some(name) = node
                        .child_by_field_name("alias")
                        .or_else(|| children.last().copied())
                    {
                        index.pattern(view, name, scope(view, node)?, name.end_byte())?;
                    }
                }
                "case_pattern" => {
                    if let [name] = view.children(node)?.as_slice()
                        && name.kind() == "dotted_name"
                        && name.named_child_count() == 1
                    {
                        index.bind(
                            view.text(*name),
                            scope(view, node)?,
                            node.end_byte(),
                            Target::Other,
                        );
                    }
                }
                _ => {}
            }
        }
        // A deferred scope starts after its parent in source order. Resolve
        // outer groups first and preserve assignment order within each group.
        for alias in aliases.into_values().flatten() {
            view.charge()?;
            let target = index.value(view, alias.value)?;
            index.bind(alias.name, alias.owner, alias.from, target);
        }
        Ok(index)
    }

    fn bind(&mut self, name: &'a str, owner: Node<'_>, from: usize, target: Target) {
        self.symbols
            .entry((name, owner.id()))
            .or_default()
            .insert(from, target);
    }

    fn pattern(
        &mut self,
        view: &View<'a>,
        root: Node<'a>,
        owner: Node<'a>,
        from: usize,
    ) -> Result<()> {
        let mut pending = vec![root];
        while let Some(item) = pending.pop() {
            view.charge()?;
            match item.kind() {
                "identifier" => self.bind(view.text(item), owner, from, Target::Other),
                "default_parameter" | "typed_default_parameter" => {
                    pending.extend(item.child_by_field_name("name"))
                }
                "typed_parameter" => pending.extend(view.children(item)?.first().copied()),
                "list_splat_pattern"
                | "dictionary_splat_pattern"
                | "list_pattern"
                | "tuple_pattern"
                | "pattern_list"
                | "as_pattern_target"
                | "parameters"
                | "lambda_parameters" => pending.extend(view.children(item)?),
                _ => {}
            }
        }
        Ok(())
    }

    fn import(&mut self, view: &View<'a>, node: Node<'a>) -> Result<()> {
        let owner = scope(view, node)?;
        let module = node
            .child_by_field_name("module_name")
            .map(|m| Target::module(view.text(m)));
        let mut cursor = node.walk();
        for item in node.children_by_field_name("name", &mut cursor) {
            view.charge()?;
            let name = item.child_by_field_name("name").unwrap_or(item);
            let local = item
                .child_by_field_name("alias")
                .unwrap_or_else(|| name.named_child(0).unwrap_or(name));
            let target = match module {
                Some(module) => module.member(view.text(name)),
                None if item.kind() == "aliased_import" => Target::module(view.text(name)),
                None => Target::module(view.text(local)),
            };
            self.bind(view.text(local), owner, node.end_byte(), target);
        }
        Ok(())
    }

    fn lookup(&self, view: &View<'a>, node: Node<'a>) -> Result<Target> {
        let name = view.text(node);
        let mut owner = scope(view, node)?;
        let mut deferred = false;
        let mut global = false;
        loop {
            view.charge()?;
            let key = (name, owner.id());
            let module = owner.kind() == "module";
            let function = matches!(owner.kind(), "function_definition" | "lambda");
            if !global || module {
                let position = if deferred {
                    usize::MAX
                } else {
                    node.start_byte()
                };
                let definitions = self.symbols.get(&key);
                if let Some((_, target)) =
                    definitions.and_then(|m| m.range(..=position).next_back())
                {
                    return Ok(*target);
                }
                if let Some(&redirect) = self.redirects.get(&key) {
                    global = redirect;
                } else if definitions.is_some() && function {
                    // A later local assignment makes an earlier use unbound.
                    return Ok(Target::Other);
                }
            }
            if module {
                break;
            }
            deferred |= function || owner.kind() == "generator_expression";
            // A class namespace is visible to statements and defaults in
            // that class only. Nested scopes do not close over it.
            owner = scope(view, owner)?;
            while owner.kind() == "class_definition" {
                owner = scope(view, owner)?;
            }
        }
        Ok(Target::unbound(name))
    }

    fn reference(view: &View<'a>, expr: Node<'a>) -> Result<Option<(Node<'a>, Vec<&'a str>)>> {
        let mut node = view.unparen(expr)?;
        // Chained assignments and assignment expressions yield the same RHS.
        while matches!(node.kind(), "assignment" | "named_expression") {
            view.charge()?;
            let Some(rhs) = node
                .child_by_field_name("right")
                .or_else(|| node.child_by_field_name("value"))
            else {
                return Ok(None);
            };
            node = view.unparen(rhs)?;
        }
        let mut members = Vec::new();
        while node.kind() == "attribute" {
            view.charge()?;
            let member = node
                .child_by_field_name("attribute")
                .context("Missing Python attribute")?;
            members.push(view.text(member));
            node = view.unparen(
                node.child_by_field_name("object")
                    .context("Missing Python receiver")?,
            )?;
        }
        if node.kind() != "identifier" {
            return Ok(None);
        }
        Ok(Some((node, members)))
    }

    fn value(&self, view: &View<'a>, expr: Node<'a>) -> Result<Target> {
        let Some((node, members)) = Self::reference(view, expr)? else {
            return Ok(Target::Other);
        };
        let mut target = self.lookup(view, node)?;
        for member in members.into_iter().rev() {
            target = target.member(member);
        }
        Ok(target)
    }

    pub(crate) fn call(&self, view: &View<'a>, node: Node<'a>) -> Result<Target> {
        if node.kind() != "call" {
            return Ok(Target::Other);
        }
        let target = self.value(
            view,
            node.child_by_field_name("function")
                .context("Missing Python call target")?,
        )?;
        if target == Target::MutableFactory {
            let args = node
                .child_by_field_name("arguments")
                .context("Missing Python factory arguments")?;
            return Ok(if view.children(args)?.is_empty() {
                Target::Mutable
            } else {
                Target::Other
            });
        }
        Ok(target)
    }
}

/// Stable positions only. No borrowed nodes, policy filters, selected lines
/// or verdicts may be shared across the four call-site checks.
#[derive(Debug)]
pub(crate) struct Call {
    pub target: Target,
    pub bytes: std::ops::Range<usize>,
    pub lines: crate::domain::Range,
    // If the callee up to and including '(' crosses rows, use the token
    // index for the caller's diff. Otherwise the first row is sufficient.
    pub multiline_focus_end: Option<usize>,
}

pub(crate) fn resolve(view: &View<'_>) -> Result<Vec<Call>> {
    let index = Python::new(view)?;
    let mut calls = Vec::new();
    for &node in &view.nodes {
        view.charge()?;
        let target = index.call(view, node)?;
        if matches!(
            target,
            Target::Evaluate | Target::Print | Target::PathOperation | Target::Sleep
        ) {
            let multiline_focus_end = if target == Target::Evaluate {
                let args = node
                    .child_by_field_name("arguments")
                    .context("Missing Python arguments")?;
                (args.start_position().row != node.start_position().row)
                    .then_some(args.start_byte() + 1)
            } else {
                None
            };
            calls.push(Call {
                target,
                multiline_focus_end,
                bytes: node.byte_range(),
                lines: crate::domain::Range {
                    start_line: node.start_position().row + 1,
                    end_line: node.end_position().row
                        + usize::from(node.end_position().column != 0),
                },
            });
        }
    }
    Ok(calls)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::source_analysis::syntax::review;
    use std::time::Duration;

    fn hits(source: &str, target: Target) -> Vec<usize> {
        let deadline = Instant::now() + Duration::from_secs(5);
        let bytes = source.as_bytes();
        let tree = review::parse(bytes, "python", "calls.py", deadline).unwrap();
        let view = View::for_kinds(&tree, bytes, &BTreeSet::new(), deadline, 0, KINDS).unwrap();
        let index = Python::new(&view).unwrap();
        view.nodes
            .iter()
            .filter(|n| index.call(&view, **n).unwrap() == target)
            .map(|n| n.start_position().row + 1)
            .collect()
    }

    #[test]
    fn module_edits_agree_with_full_binding_resolution_for_each_pair_of_lines() {
        let source = r#"from builtins import eval as run
value = run(first); eval(other)
if enabled:
    value = (
        run
        # A changed comment between the callee and its arguments is inert.
    )(second)
    exec(record)
def invoke():
    return run(later)
deferred = lambda: future(raw)
items = (future(v) for v in values)
run = parse
from builtins import exec as future
value = f"{future(last)}"
import builtins as module
read = module.eval
first = second = read
first(message); second(text)
if (检查 := second):
    检查(name)
# Referencing a name in a comment cannot bind it.
class Reader:
    callback = first
    def run(self, value=callback(raw)):
        return reader(value)
reader = 检查
def hidden():
    read(text)
    read = custom
"#;
        let deadline = Instant::now() + Duration::from_secs(10);
        let bytes = source.as_bytes();
        let tree = review::parse(bytes, "python", "orders.py", deadline).unwrap();
        let selected = |view: &View<'_>| {
            resolve(view)
                .unwrap()
                .into_iter()
                .filter_map(|call| {
                    let focus =
                        call.bytes.start..call.multiline_focus_end.unwrap_or(call.bytes.start + 1);
                    (call.target == Target::Evaluate && view.changed(focus))
                        .then_some(call.lines.start_line)
                })
                .collect::<Vec<_>>()
        };
        let n = source.lines().count();
        for first in 1..=n {
            for last in first..=n {
                let lines = BTreeSet::from([first, last]);
                let full = View::for_kinds(&tree, bytes, &lines, deadline, 0, KINDS).unwrap();
                let edited = edited_view(&tree, bytes, &lines, deadline).unwrap();
                let linked = linked_statements(&tree, bytes, &lines, deadline).unwrap();
                assert_eq!(selected(&linked), selected(&full), "linked {lines:?}");
                assert_eq!(selected(&edited), selected(&full), "{lines:?}");
                if last == 2 {
                    assert!(edited.nodes.len() < full.nodes.len());
                    assert_eq!(selected(&edited), [2, 2]);
                }
                if first == last && (9..=12).contains(&first) {
                    assert_eq!(edited.nodes, full.nodes);
                }
            }
        }
        assert!(edited_view(&tree, bytes, &BTreeSet::new(), deadline).is_err());
        assert!(linked_statements(&tree, bytes, &BTreeSet::from([0]), deadline).is_err());
        assert!(linked_statements(&tree, bytes, &BTreeSet::from([1]), Instant::now()).is_err());
    }

    #[test]
    fn aliases_observe_complete_outer_scopes_and_local_binding_order() {
        let source = r#"def via_late_import():
    delegate = emit
    delegate("seen")
    later = wait
    later(1)
    join = paths.join
    join("a", "b")
    run = evaluate
    run("1")
    factory = make
    def child(items=factory()): pass
def via_late_shadow():
    writer = print
    writer("safe")
    parser = eval
    parser("1")
def via_later_local():
    writer = emit
    writer("unbound")
    emit = custom
def outer():
    def inner():
        alias = action
        alias("seen")
    action = emit
    return inner
from builtins import print as emit, eval as evaluate, list as make
from time import sleep as wait
from os import path as paths
print = log
eval = parse
"#;
        assert_eq!(hits(source, Target::Print), [3, 24]);
        assert_eq!(hits(source, Target::Sleep), [5]);
        assert_eq!(hits(source, Target::PathOperation), [7]);
        assert_eq!(hits(source, Target::Evaluate), [9]);
        assert_eq!(hits(source, Target::Mutable), [11]);

        let order = r#"first = print
class print:
    writer = print
    writer("class")
after = print
first("before")
after("after")
def nested():
    class C:
        alias = later
        alias("class")
    local = later
    local("seen")
    local = custom
    local("other")
later = first
"#;
        assert_eq!(hits(order, Target::Print), [4, 6, 11, 13]);
        let gen_expr = "values = (emit(i) for i in items)\nfrom builtins import print as emit";
        assert_eq!(hits(gen_expr, Target::Print), [1]);
        let chain = "a = b = print\na(1)\nb(2)\nif (c := a): c(3)\n(d := c)(4)\n";
        assert_eq!(hits(chain, Target::Print), [2, 3, 4, 5]);
    }

    #[test]
    fn aliases_use_the_correct_module_and_rebinding_point() {
        let src = r#"import os, builtins as b
import os.path as path
from os.path import (exists as exists_here, join)
emit = b.print
emit(path.join("x", "y"))
emit = log
emit(exists_here("here"))
f = join
f("a","b")
from .os import path
path.join("x","y")
from user import print, os
print(os.path.abspath('x'))
b.print((b.eval)(x))
from builtins import exec as run
run(x)
import os.path
os.path.relpath("foo")
import os as disk
(disk.path).getmtime("x")
disk.path.custom()
other.print("docs")
disk.path = fake
"#;
        assert_eq!(hits(src, Target::PathOperation), [5, 7, 9, 18, 20]);
        assert_eq!(hits(src, Target::Print), [5, 14]);
        assert_eq!(hits(src, Target::Evaluate), [14, 16]);
    }

    #[test]
    fn defaults_run_before_parameters_bind_and_class_methods_skip_class_locals() {
        let src = r#"from builtins import set as make
def f(list=list(), *, x=dict(), y=make()):
    list()
    def inner(x=list(), y=dict()): return x
class C:
    dict = custom
    def method(self, x=dict()):
        return dict()
def other():
    def set(): return 1
    def g(x=set()): return x
def list_factory(list: Fn, **dict):
    return (list(), dict())
func = lambda set=set(): set()
def wrapped():
    def inner():
        return list()
    list = factory
    return inner()
dict()
dict = factory
dict()
"#;
        // The nested function sees the final global binding, not the class member.
        // Calling f with a custom list after the final 'dict = factory'
        // uses both replacements when inner is defined. The outer defaults
        // have already been evaluated. Compare the unshadowed version too.
        assert_eq!(hits(src, Target::Mutable), [2, 2, 2, 14, 20]);
        let with_builtin = src.replace("dict = factory\ndict()", "dict()");
        assert_eq!(
            hits(&with_builtin, Target::Mutable),
            [2, 2, 2, 4, 8, 14, 20, 21]
        );
        assert_eq!(
            hits(
                "class C:\n    list = other\n    def f(self,x=list()):return list()\n",
                Target::Mutable
            ),
            [3]
        );
    }

    #[test]
    fn annotation_only_statements_reserve_locals_but_do_not_assign_module_or_class_values() {
        let source = r#"print: Callable
list: type
print("module")
def collect(items=list()): pass
class Results:
    print: Callable
    print("class")
    def run(self, items=list()): pass
def helper():
    print: Callable
    print("unbound local")
print: Callable=log
print("other")
"#;
        assert_eq!(hits(source, Target::Print), [3, 7]);
        assert_eq!(hits(source, Target::Mutable), [4, 8]);
    }

    #[test]
    fn comprehension_and_control_bindings_shadow_names_in_their_scopes() {
        let src = r#"from time import sleep as pause
import asyncio as loop
pause(1)
async def test():
    await loop.sleep(1)
def fake(pause):
    pause(1)
def skip():
    pause(1)
    pause = custom
[pause(1) for pause in pause(2)]
(pause(1) for x,pause in pairs)
pause(1)
def nested():
    with lock() as pause: pause(1)
def trap():
    try: work()
    except Exception as pause: pause(1)
for x, pause in callbacks:
    pause(1)
"#;
        assert_eq!(hits(src, Target::Sleep), [3, 5, 11, 13]);
    }

    #[test]
    fn binding_forms_do_not_turn_arbitrary_receivers_into_builtins() {
        for statement in [
            "print, other = callbacks",
            "(print, *rest) = callbacks",
            "[print] = callbacks",
            "def print(value): pass",
            "if (print := custom): pass",
            "match pair:\n        case (print, x): pass",
            "match obj:\n        case value as print: pass",
            "from utils import print",
            "import logger as print",
            "class print: pass",
            "print += more",
        ] {
            let src = format!("def skip():\n    {statement}\n    print(value)\nprint(value)\n");
            assert_eq!(hits(&src, Target::Print), [src.lines().count()], "{src}");
        }
        let src = "def f(print):\n    def g():\n        global print\n        print(x)\n    def h():\n        nonlocal print\n        print(x)\n";
        assert_eq!(hits(src, Target::Print), [4]);
        let src = "def f(*print: Args): print(x)\nobj().print(x)\n(lambda print: print(x))(log)\nf'{print(value)}'\n";
        assert_eq!(hits(src, Target::Print), [4]);
    }
}
