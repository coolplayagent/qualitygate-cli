//! Python call targets from explicit imports, simple aliases and lexical scopes.
//! A function's defaults are evaluated outside its body, in the enclosing scope.
use super::review::{View, sparse_edits};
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
    Tempfile,
    Tarfile,
    TarOpen,
    TarArchive,
    DataFilter,
    Print,
    Sleep,
    PathOperation,
    Evaluate,
    Mktemp,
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
            "tempfile" => Self::Tempfile,
            "tarfile" => Self::Tarfile,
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
            (Self::Tempfile, "mktemp") => Self::Mktemp,
            (Self::Tarfile, "open" | "TarFile") | (Self::TarOpen, "open") => Self::TarOpen,
            (Self::Tarfile, "data_filter") => Self::DataFilter,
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
            "builtins" | "os" | "time" | "asyncio" | "tempfile" | "tarfile" => Self::module(name),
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
    if sparse_edits(tree, lines) {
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

fn collect_reference<'a>(
    view: &View<'a>,
    expression: Node<'a>,
    names: &mut BTreeSet<&'a str>,
) -> Result<()> {
    if let Some((root, _)) = Python::reference(view, expression)? {
        names.insert(view.text(root));
    }
    Ok(())
}

/// Pair names only when the source fixes their positions. Unpacking an
/// arbitrary iterable or a starred element can move every following value.
/// The right-hand sides keep their original positions, so a swap reads
/// both old bindings before either new binding becomes visible.
fn unpacked<'a>(
    view: &View<'a>,
    assignment: Node<'a>,
    left: Node<'a>,
) -> Result<Vec<(Node<'a>, Node<'a>)>> {
    if assignment.kind() != "assignment"
        || !matches!(
            left.kind(),
            "pattern_list" | "tuple_pattern" | "list_pattern"
        )
    {
        return Ok(Vec::new());
    }
    let Some(right) = assignment.child_by_field_name("right") else {
        return Ok(Vec::new());
    };
    let names = view.children(left)?;
    if names.iter().any(|n| n.kind() != "identifier") {
        return Ok(Vec::new());
    }
    if left.kind() == "tuple_pattern"
        && let [name] = names.as_slice()
    {
        // In (run) = value the parentheses just group a single name.
        let mut comma = false;
        for child in left.children(&mut left.walk()) {
            view.charge()?;
            comma |= child.kind() == ",";
        }
        if !comma {
            return Ok(vec![(*name, right)]);
        }
    }
    let value = view.unparen(right)?;
    if !matches!(value.kind(), "expression_list" | "tuple" | "list") {
        return Ok(Vec::new());
    }
    let values = view.children(value)?;
    if names.len() != values.len() || values.iter().any(|n| n.kind() == "list_splat") {
        return Ok(Vec::new());
    }
    Ok(names.into_iter().zip(values).collect())
}

/// Follow call targets and assignment values until no new names remain.
fn linked_statements<'a>(
    tree: &'a Tree,
    bytes: &'a [u8],
    lines: &BTreeSet<usize>,
    deadline: Instant,
) -> Result<View<'a>> {
    super::review::linked_statements(
        tree,
        bytes,
        lines,
        deadline,
        super::review::StatementSelection {
            kinds: KINDS,
            neighbors: false,
            deferred: Some(touches_deferred),
            references: collect_reference,
            after_bindings: None,
        },
        |view, node, edited, names| {
            let candidate = edited && node.kind() == "call" && view.changed(node.byte_range());
            if candidate && let Some(expr) = node.child_by_field_name("function") {
                collect_reference(view, expr, &mut names.needed)?;
            } else if matches!(node.kind(), "assignment" | "named_expression")
                && let Some(left) = node
                    .child_by_field_name("left")
                    .or_else(|| node.child_by_field_name("name"))
            {
                if left.kind() == "identifier" {
                    names.bind(view.text(left), node, None);
                } else {
                    for (name, value) in unpacked(view, node, left)? {
                        names.bind(view.text(name), value, None);
                    }
                }
            }
            Ok(candidate)
        },
    )
}

type ScopeHistory = BTreeMap<usize, BTreeMap<usize, Target>>;

#[derive(Default)]
pub(crate) struct Python<'a> {
    // Source position distinguishes a module binding from a later reassignment.
    symbols: BTreeMap<&'a str, ScopeHistory>,
    redirects: BTreeMap<(&'a str, usize), bool>,
}

/// The nearest lexical owner, including a class suite nested inside a function.
pub(crate) fn scope<'a>(view: &View<'a>, mut child: Node<'a>) -> Result<Node<'a>> {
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
        Self::index(view, classify, false)
    }

    pub(crate) fn for_archives(view: &View<'a>) -> Result<Self> {
        Self::index(view, |_| Ok(Target::Other), true)
    }

    fn index(
        view: &View<'a>,
        classify: impl Fn(Node<'a>) -> Result<Target>,
        archives: bool,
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
                                .entry(view.text(left))
                                .or_default()
                                .entry(owner.id())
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
                        let pairs = unpacked(view, node, left)?;
                        if !pairs.is_empty() {
                            let group = aliases.entry(evaluation_group(view, owner)?).or_default();
                            group.extend(pairs.into_iter().map(|(name, value)| Alias {
                                name: view.text(name),
                                owner,
                                from: node.end_byte(),
                                value,
                            }));
                        }
                        continue;
                    }
                    let name = view.text(left);
                    let from = node.end_byte();
                    // Reserve even later local names before resolving any alias.
                    index.bind(name, owner, from, Target::Other);
                    if let Some(value) = node
                        .child_by_field_name("right")
                        .or_else(|| node.child_by_field_name("value"))
                        && (archives
                            || matches!(
                                value.kind(),
                                "identifier"
                                    | "attribute"
                                    | "parenthesized_expression"
                                    | "assignment"
                                    | "named_expression"
                            ))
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
                        let owner = scope(view, node)?;
                        index.pattern(view, name, owner, name.end_byte())?;
                        if archives
                            && node.parent().is_some_and(|p| p.kind() == "with_item")
                            && let [value, _] = children.as_slice()
                            && let [target] = view.children(name)?.as_slice()
                            && target.kind() == "identifier"
                        {
                            aliases
                                .entry(evaluation_group(view, owner)?)
                                .or_default()
                                .push(Alias {
                                    name: view.text(*target),
                                    owner,
                                    from: name.end_byte(),
                                    value: *value,
                                });
                        }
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
            let target = if archives {
                index.archive_value(view, alias.value)?
            } else {
                index.value(view, alias.value)?
            };
            index.bind(alias.name, alias.owner, alias.from, target);
        }
        Ok(index)
    }

    fn bind(&mut self, name: &'a str, owner: Node<'_>, from: usize, target: Target) {
        self.symbols
            .entry(name)
            .or_default()
            .entry(owner.id())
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
        // With no binding in any scope, walking the parents would end
        // at the same unbound name. A global/nonlocal declaration only
        // redirects the search. Even annotation-only locals are indexed.
        let Some(scopes) = self.symbols.get(name) else {
            view.charge()?;
            return Ok(Target::unbound(name));
        };
        let mut owner = scope(view, node)?;
        let mut deferred = false;
        let mut global = false;
        loop {
            view.charge()?;
            let module = owner.kind() == "module";
            let function = matches!(owner.kind(), "function_definition" | "lambda");
            if !global || module {
                let position = if deferred {
                    usize::MAX
                } else {
                    node.start_byte()
                };
                let definitions = scopes.get(&owner.id());
                if let Some((_, target)) =
                    definitions.and_then(|m| m.range(..=position).next_back())
                {
                    return Ok(*target);
                }
                if let Some(&redirect) = self.redirects.get(&(name, owner.id())) {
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

    pub(crate) fn archive_value(&self, view: &View<'a>, expr: Node<'a>) -> Result<Target> {
        let expr = view.unparen(expr)?;
        if expr.kind() == "call" && self.call(view, expr)? == Target::TarOpen {
            return Ok(Target::TarArchive);
        }
        self.value(view, expr)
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
/// or verdicts may be shared across call-site checks.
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
            Target::Evaluate
                | Target::Mktemp
                | Target::Print
                | Target::PathOperation
                | Target::Sleep
        ) {
            let multiline_focus_end = if matches!(target, Target::Evaluate | Target::Mktemp) {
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
                lines: super::review::lines(node),
            });
        }
    }
    Ok(calls)
}

#[cfg(test)]
#[path = "python_calls_tests.rs"]
mod tests;
