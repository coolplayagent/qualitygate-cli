//! JavaScript global calls. Resolve values in this file only.
//! A type assertion does not change the runtime value of its operand.
use super::{
    syntax::{
        review::{self, CallTarget, ChangedCall, View},
        ts_destructured_key, ts_member,
    },
    typescript_bindings::{
        TS_FUNCTIONS, TypeScript, ts_binding_scope, ts_pattern, ts_value_pattern,
    },
};
use anyhow::{Context, Result};
use std::{
    collections::{BTreeMap, BTreeSet},
    sync::LazyLock,
    time::Instant,
};
use tree_sitter::{Node, Tree};

pub(crate) static KINDS: LazyLock<Vec<&str>> = LazyLock::new(|| {
    let mut kinds = TypeScript::CALL_KINDS.to_vec();
    kinds.extend([
        "new_expression",
        "identifier",
        "assignment_expression",
        "augmented_assignment_expression",
        "update_expression",
        "unary_expression",
        "function_signature",
        "import_alias",
        "internal_module",
    ]);
    kinds
});

pub(crate) fn edited_view<'a>(
    tree: &'a Tree,
    bytes: &'a [u8],
    lines: &BTreeSet<usize>,
    deadline: Instant,
) -> Result<View<'a>> {
    if review::sparse_edits(tree, lines) {
        return linked_statements(tree, bytes, lines, deadline);
    }
    View::for_kinds(tree, bytes, lines, deadline, 0, &KINDS)
}

fn linked_statements<'a>(
    tree: &'a Tree,
    bytes: &'a [u8],
    lines: &BTreeSet<usize>,
    deadline: Instant,
) -> Result<View<'a>> {
    // Even module-level reads can be shadowed by a later declaration.
    review::linked_statements(
        tree,
        bytes,
        lines,
        deadline,
        review::StatementSelection {
            kinds: &KINDS,
            neighbors: true,
            deferred: None,
            references: collect_names,
            after_bindings: Some(timer_dependencies),
        },
        |view, node, edited, names| {
            let expression = match node.kind() {
                "call_expression" if edited && view.changed(node.byte_range()) => {
                    node.child_by_field_name("function")
                }
                "new_expression" if edited && view.changed(node.byte_range()) => {
                    node.child_by_field_name("constructor")
                }
                "identifier" if edited && view.text(node) == "new" => {
                    // A keyword-only edit can leave the callee on an unchanged line.
                    split_constructor(view, node)?.and_then(|operand| match operand.kind() {
                        "call_expression" => operand.child_by_field_name("function"),
                        _ => Some(operand),
                    })
                }
                kind if kind == "variable_declarator" || is_assignment(node) => {
                    link_write(view, node, names)?;
                    None
                }
                _ => None,
            };
            if let Some(expr) = expression {
                collect_names(view, expr, &mut names.needed)?;
            }
            Ok(edited
                && match node.kind() {
                    "call_expression" | "new_expression" => view.changed(node.byte_range()),
                    // The changed operand may be in the next statement.
                    "identifier" => expression.is_some(),
                    _ => false,
                })
        },
    )
}

fn is_assignment(node: Node<'_>) -> bool {
    match node.kind() {
        "assignment_expression" | "augmented_assignment_expression" | "update_expression" => true,
        "for_in_statement" => node.child_by_field_name("kind").is_none(),
        "unary_expression" => node
            .child_by_field_name("operator")
            .is_some_and(|op| op.kind() == "delete"),
        _ => false,
    }
}

fn write_target<'a>(view: &View<'a>, node: Node<'a>) -> Result<Option<Node<'a>>> {
    let field = match node.kind() {
        "variable_declarator" => "name",
        "update_expression" | "unary_expression" => "argument",
        _ => "left",
    };
    let Some(target) = node.child_by_field_name(field) else {
        return Ok(None);
    };
    // Parentheses preserve a reference. A sequence yields a value, so
    // delete (0, window.eval) cannot remove the property or a local name.
    let target = view.unparen(target)?;
    if node.kind() == "unary_expression" && ts_member(target, view.bytes).is_none() {
        return Ok(None);
    }
    Ok(Some(target))
}

fn write_value<'a>(view: &View<'a>, node: Node<'a>) -> Result<Option<Node<'a>>> {
    Ok(match node.kind() {
        "variable_declarator" => node.child_by_field_name("value"),
        "assignment_expression" if standalone(view, node)? => node.child_by_field_name("right"),
        _ => None,
    })
}

fn link_write<'a>(
    view: &View<'a>,
    node: Node<'a>,
    names: &mut review::Dependencies<'a>,
) -> Result<()> {
    let Some(pattern) = write_target(view, node)? else {
        return Ok(());
    };
    let value = write_value(view, node)?;
    if let Some((object, key)) = ts_member(pattern, view.bytes) {
        if Value::tracked(key) {
            // The receiver may be an alias or a local object. Resolution
            // needs the receiver's binding even when the write invalidates.
            names.bind(key, object, None);
            if let Some(value) = value {
                names.bind(key, value, None);
            }
        }
    } else if let Some(value) = value {
        for name in ts_pattern(view, pattern)? {
            let key = ts_destructured_key(pattern, name, view.bytes);
            if name == pattern || key.is_some() {
                names.bind(view.text(name), value, key.filter(|k| Value::tracked(k)));
            }
        }
    }
    Ok(())
}

// Only string timers depend on an argument's value. Resolve the callee
// first, including renamed and reassigned timers, so a common argument of
// an unrelated call cannot drag a whole generated module into the view.
fn timer_dependencies<'a>(view: &View<'a>) -> Result<BTreeSet<&'a str>> {
    let mut names = BTreeSet::new();
    let mut bindings = None;
    visit_changed(view, |start, node| {
        if start.kind() != "call_expression" {
            return Ok(());
        }
        let Some(args) = node.child_by_field_name("arguments") else {
            return Ok(());
        };
        let Some(first) = first_argument(view, args)? else {
            return Ok(());
        };
        if !view.changed(node.start_byte()..first.end_byte())
            || !matches!(
                operand(view, first)?.kind(),
                "identifier" | "binary_expression"
            )
        {
            return Ok(());
        }
        let callee = node
            .child_by_field_name("function")
            .context("Missing JavaScript call target")?;
        let index = match &bindings {
            Some(index) => index,
            None => bindings.insert(Index::new(view)?),
        };
        if index.value(view, callee)? == Value::Timer {
            collect_names(view, first, &mut names)?;
        }
        Ok(())
    })?;
    Ok(names)
}

// Follow the same expression forms as value resolution. Text search can
// add context, but only the lexical index establishes a target.
fn collect_names<'a>(view: &View<'a>, expr: Node<'a>, names: &mut BTreeSet<&'a str>) -> Result<()> {
    let mut pending = vec![expr];
    while let Some(part) = pending.pop() {
        view.charge()?;
        let node = operand(view, part)?;
        if node.kind() == "identifier" {
            names.insert(view.text(node));
        } else if let Some((object, key)) = ts_member(node, view.bytes) {
            if Value::tracked(key) {
                names.insert(key);
            }
            pending.push(object);
        } else if let Some(pair) = addition(node)? {
            pending.extend(pair);
        }
    }
    Ok(())
}

fn addition(node: Node<'_>) -> Result<Option<[Node<'_>; 2]>> {
    if node.kind() != "binary_expression"
        || node
            .child_by_field_name("operator")
            .is_none_or(|op| op.kind() != "+")
    {
        return Ok(None);
    }
    Ok(Some([
        node.child_by_field_name("left")
            .context("Missing left operand")?,
        node.child_by_field_name("right")
            .context("Missing right operand")?,
    ]))
}

fn first_argument<'a>(view: &View<'a>, args: Node<'a>) -> Result<Option<Node<'a>>> {
    if args.kind() == "arguments" {
        for arg in args.named_children(&mut args.walk()) {
            view.charge()?;
            if !arg.is_extra() {
                return Ok(Some(arg));
            }
        }
    }
    Ok(None)
}

/// Resolve all global calls in a single visit. Skip binding collection when
/// the selection contains no candidate call.
pub(crate) fn resolve(view: &View<'_>) -> Result<Vec<ChangedCall>> {
    let mut bindings = None;
    let mut calls = Vec::new();
    visit_changed(view, |start, expression| {
        let bytes = start.start_byte()..expression.end_byte();
        let index = match &bindings {
            Some(index) => index,
            None => bindings.insert(Index::new(view)?),
        };
        let constructor = start.kind() != "call_expression";
        if let Some((target, end)) = index.focus(view, expression, constructor)?
            && view.changed(bytes.start..end)
        {
            let mut lines = review::lines(expression);
            lines.start_line = start.start_position().row + 1;
            calls.push(ChangedCall {
                target,
                kind: if constructor {
                    "new_expression"
                } else {
                    "call_expression"
                },
                bytes,
                lines,
            });
        }
        Ok(())
    })?;
    Ok(calls)
}

// A split constructor has the shape of a call in the following statement.
// Use the same interpretation when selecting dependencies and reporting.
fn visit_changed<'a>(
    view: &View<'a>,
    mut visit: impl FnMut(Node<'a>, Node<'a>) -> Result<()>,
) -> Result<()> {
    let mut split = None;
    for &node in &view.nodes {
        view.charge()?;
        let (start, expression) = match node.kind() {
            "identifier" if view.text(node) == "new" => {
                let Some(expr) = split_constructor(view, node)? else {
                    continue;
                };
                split = Some(expr.id());
                (node, expr)
            }
            "new_expression" | "call_expression" if Some(node.id()) != split => (node, node),
            _ => continue,
        };
        if view.changed(start.start_byte()..expression.end_byte()) {
            visit(start, expression)?;
        }
    }
    Ok(())
}

// TypeScript can parse a line-final 'new' as an identifier and start a
// separate statement at its operand. Only join adjacent syntax with no
// intervening tokens except comments. Keep the original byte positions.
fn split_constructor<'a>(view: &View<'a>, keyword: Node<'a>) -> Result<Option<Node<'a>>> {
    let mut node = keyword;
    while let Some(parent) = node.parent() {
        view.charge()?;
        let mut next = node.next_sibling();
        while let Some(extra) = next.filter(|n| n.is_extra()) {
            view.charge()?;
            next = extra.next_sibling();
        }
        if let Some(sibling) = next {
            if sibling.kind() != "expression_statement"
                || sibling.start_position().row <= keyword.end_position().row
            {
                return Ok(None);
            }
            // The following statement can continue past the constructor.
            // Follow only nodes starting at its first token. In e.g.
            // Build(x).bind(y) the innermost such call is Build(x).
            // Without arguments keep the whole member, e.g. host.Function.
            let mut operand = None;
            let mut current = sibling;
            while let Some(first) = current.named_child(0) {
                view.charge()?;
                if first.start_byte() != sibling.start_byte() {
                    break;
                }
                match first.kind() {
                    "call_expression" => operand = Some(first),
                    "identifier" | "member_expression" | "subscript_expression"
                        if operand.is_none() =>
                    {
                        operand = Some(first);
                    }
                    _ => {}
                }
                current = first;
            }
            return Ok(operand);
        }
        node = parent;
    }
    Ok(None)
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Value {
    Browser,
    Evaluate,
    Dialog,
    Function,
    Timer,
    Text,
    Other,
}

impl Value {
    fn global(name: &str) -> Self {
        match name {
            "window" | "globalThis" => Self::Browser,
            "eval" => Self::Evaluate,
            "alert" | "confirm" | "prompt" => Self::Dialog,
            "Function" => Self::Function,
            "setTimeout" | "setInterval" => Self::Timer,
            _ => Self::Other,
        }
    }

    fn tracked(key: &str) -> bool {
        matches!(
            Self::global(key),
            Self::Evaluate | Self::Dialog | Self::Function | Self::Timer
        )
    }
}

type History = BTreeMap<usize, Value>;
type Bindings<'a> = BTreeMap<&'a str, BTreeMap<usize, History>>;

/// Scope IDs are tree-local. Only resolved source locations may outlive the view.
#[derive(Default)]
struct Index<'a> {
    names: Bindings<'a>,
    globals: Bindings<'a>,
}

struct Write<'a> {
    name: Node<'a>,
    scope: Option<Node<'a>>,
    from: usize,
    value: Option<Node<'a>>,
    property: Option<&'a str>,
}

impl<'a> Index<'a> {
    fn new(view: &View<'a>) -> Result<Self> {
        let mut index = Self::default();
        let mut groups = BTreeMap::<usize, Vec<Write<'a>>>::new();
        for &node in &view.nodes {
            view.charge()?;
            let assignment = is_assignment(node);
            let pattern = match node.kind() {
                "function_signature" | "internal_module" => node.child_by_field_name("name"),
                "import_alias" => node.named_child(0),
                _ if assignment => write_target(view, node)?,
                _ => ts_value_pattern(view, node)?,
            };
            let Some(pattern) = pattern else { continue };
            let owner = if assignment {
                None
            } else {
                let Some(scope) = ts_binding_scope(view, node)? else {
                    continue;
                };
                Some(scope)
            };
            let value = write_value(view, node)?;
            // A for-in/of target has its iteration value in the body.
            let iteration = node.kind() == "for_in_statement";
            let from = if iteration {
                node.child_by_field_name("body")
                    .context("Missing iteration body")?
                    .start_byte()
            } else {
                node.end_byte()
            };
            let names = if assignment
                && ts_member(pattern, view.bytes).is_some_and(|(_, key)| Value::tracked(key))
            {
                vec![pattern]
            } else {
                ts_pattern(view, pattern)?
            };
            for name in names {
                if let Some(scope) = owner {
                    // Reserve the name before resolving any initializer. Even
                    // a later lexical declaration hides the global value.
                    Self::bind(&mut index.names, view.text(name), scope, 0, Value::Other);
                }
                if !assignment && !iteration && value.is_none() {
                    continue;
                }
                let property = ts_destructured_key(pattern, name, view.bytes);
                let value = value.filter(|_| name == pattern || property.is_some());
                let group = view
                    .ancestor(node, TS_FUNCTIONS)?
                    .map_or(0, |f| f.start_byte() + 1);
                groups.entry(group).or_default().push(Write {
                    name,
                    scope: owner,
                    from,
                    value,
                    property,
                });
            }
        }
        // Resolve enclosing scopes first. A deferred function can see a
        // module alias declared below it. Local reads still use source order.
        for writes in groups.into_values() {
            for write in writes {
                view.charge()?;
                let mut value = match write.value {
                    Some(expr) => index.value(view, expr)?,
                    None => Value::Other,
                };
                if let Some(key) = write.property {
                    value = index.member(view, write.name, value, key)?;
                }
                index.assign(view, write, value)?;
            }
        }
        Ok(index)
    }

    fn bind(table: &mut Bindings<'a>, name: &'a str, scope: Node<'_>, from: usize, value: Value) {
        table
            .entry(name)
            .or_default()
            .entry(scope.id())
            .or_default()
            .insert(from, value);
    }

    // A write inside a function cannot change the outer scope's evidence
    // without knowing when (or even whether) that function runs.
    fn assign(&mut self, view: &View<'a>, write: Write<'a>, value: Value) -> Result<()> {
        // A lexical binding hides the bare name only. Explicit member
        // writes affect the global object only for a known browser receiver.
        let (table, text) = if let Some((object, key)) = ts_member(write.name, view.bytes) {
            if self.value(view, object)? != Value::Browser {
                return Ok(());
            }
            (&mut self.globals, key)
        } else {
            let key = view.text(write.name);
            if write.scope.is_none()
                && Value::tracked(key)
                && Self::visible(&self.names, view, write.name, key)?.is_none()
            {
                (&mut self.globals, key)
            } else {
                (&mut self.names, key)
            }
        };
        let scopes = table.get(text);
        let mut node = write.name;
        let mut branch = None;
        let mut conditional = false;
        let mut invalidate = write.from;
        while let Some(parent) = node.parent() {
            view.charge()?;
            let owner = match write.scope {
                Some(scope) => scope == parent,
                None => {
                    parent.kind() == "program"
                        || TS_FUNCTIONS.contains(&parent.kind())
                        || scopes.is_some_and(|entries| entries.contains_key(&parent.id()))
                }
            };
            if owner {
                // Only the branch that ran can use a conditional assignment.
                // At the join invalidate the old value instead of assuming
                // that a particular control-flow path was taken.
                if let Some(block) = branch {
                    Self::bind(table, text, block, write.from, value);
                }
                Self::bind(
                    table,
                    text,
                    parent,
                    invalidate,
                    if conditional { Value::Other } else { value },
                );
                return Ok(());
            }
            if !conditional
                && matches!(
                    parent.kind(),
                    "if_statement"
                        | "else_clause"
                        | "switch_case"
                        | "switch_default"
                        | "while_statement"
                        | "do_statement"
                        | "for_statement"
                        | "for_in_statement"
                        | "try_statement"
                        | "catch_clause"
                        | "ternary_expression"
                )
            {
                conditional = true;
                branch = (node.kind() == "statement_block").then_some(node);
                if parent.kind() == "if_statement"
                    && matches!(node.kind(), "statement_block" | "expression_statement")
                {
                    // The alternative still sees the pre-branch value.
                    invalidate = parent.end_byte();
                }
            }
            node = parent;
        }
        anyhow::bail!("Missing JavaScript assignment scope")
    }

    fn visible(
        table: &Bindings<'a>,
        view: &View<'a>,
        name: Node<'a>,
        text: &str,
    ) -> Result<Option<Value>> {
        if let Some(scopes) = table.get(text) {
            let mut position = name.start_byte();
            let mut node = name;
            while let Some(parent) = node.parent() {
                view.charge()?;
                if let Some(history) = scopes.get(&parent.id())
                    && let Some((_, value)) = history.range(..=position).next_back()
                {
                    return Ok(Some(*value));
                }
                if TS_FUNCTIONS.contains(&parent.kind()) {
                    position = usize::MAX;
                }
                node = parent;
            }
        }
        Ok(None)
    }

    fn member(&self, view: &View<'a>, site: Node<'a>, receiver: Value, key: &str) -> Result<Value> {
        if receiver != Value::Browser {
            return Ok(Value::Other);
        }
        Ok(Self::visible(&self.globals, view, site, key)?.unwrap_or_else(|| Value::global(key)))
    }

    fn lookup(&self, view: &View<'a>, name: Node<'a>) -> Result<Value> {
        let key = view.text(name);
        if let Some(value) = Self::visible(&self.names, view, name, key)? {
            return Ok(value);
        }
        self.member(view, name, Value::Browser, key)
    }

    fn value(&self, view: &View<'a>, expr: Node<'a>) -> Result<Value> {
        let mut node = operand(view, expr)?;
        if node.kind() == "binary_expression" {
            return self.concatenation(view, node);
        }
        let mut member = None;
        while let Some((object, key)) = ts_member(node, view.bytes) {
            view.charge()?;
            if member.is_none() {
                member = Some(key);
            } else if Value::global(key) != Value::Browser {
                return Ok(Value::Other);
            }
            node = operand(view, object)?;
        }
        let value = match node.kind() {
            "identifier" => self.lookup(view, node)?,
            "string" | "template_string" => Value::Text,
            _ => Value::Other,
        };
        match member {
            Some(key) => self.member(view, expr, value, key),
            None => Ok(value),
        }
    }

    // A successful '+' with a known string operand produces a string.
    // Walk just those operands iteratively, never arbitrary descendants.
    fn concatenation(&self, view: &View<'a>, root: Node<'a>) -> Result<Value> {
        let mut pending = vec![root];
        while let Some(part) = pending.pop() {
            view.charge()?;
            let node = operand(view, part)?;
            match node.kind() {
                "string" | "template_string" => return Ok(Value::Text),
                "identifier" if self.lookup(view, node)? == Value::Text => return Ok(Value::Text),
                _ => {
                    if let Some(pair) = addition(node)? {
                        pending.extend(pair);
                    }
                }
            }
        }
        Ok(Value::Other)
    }

    fn focus(
        &self,
        view: &View<'a>,
        node: Node<'a>,
        constructor: bool,
    ) -> Result<Option<(CallTarget, usize)>> {
        let args = node.child_by_field_name("arguments");
        let callee = match node.kind() {
            "call_expression" if args.is_some_and(|a| a.kind() == "arguments") => {
                node.child_by_field_name("function")
            }
            "new_expression" => node.child_by_field_name("constructor"),
            "identifier" | "member_expression" | "subscript_expression" if constructor => {
                Some(node)
            }
            _ => return Ok(None),
        }
        .context("Missing JavaScript call target")?;
        let target = match self.value(view, callee)? {
            Value::Function => CallTarget::Function,
            Value::Evaluate if !constructor => CallTarget::Evaluate,
            Value::Dialog if !constructor => CallTarget::Dialog,
            Value::Timer if !constructor => {
                let args = args.context("Missing timer arguments")?;
                let Some(first) = first_argument(view, args)? else {
                    return Ok(None);
                };
                return Ok((self.value(view, first)? == Value::Text)
                    .then_some((CallTarget::StringTimer, first.end_byte())));
            }
            _ => return Ok(None),
        };
        let end = args.map_or(callee.end_byte(), |args| args.start_byte() + 1);
        Ok(Some((target, end)))
    }
}

fn standalone(view: &View<'_>, mut node: Node<'_>) -> Result<bool> {
    while let Some(parent) = node.parent() {
        view.charge()?;
        if parent.kind() != "parenthesized_expression" {
            return Ok(parent.kind() == "expression_statement");
        }
        node = parent;
    }
    Ok(false)
}

fn operand<'a>(view: &View<'a>, mut node: Node<'a>) -> Result<Node<'a>> {
    loop {
        let last = match node.kind() {
            "parenthesized_expression"
            | "as_expression"
            | "satisfies_expression"
            | "non_null_expression"
            | "instantiation_expression" => false,
            "type_assertion" | "sequence_expression" => true,
            _ => return Ok(node),
        };
        let children = view.children(node)?;
        node = if last {
            children.last()
        } else {
            children.first()
        }
        .copied()
        .context("Missing JavaScript operand")?;
    }
}

#[cfg(test)]
#[path = "typescript_calls_tests.rs"]
mod tests;
