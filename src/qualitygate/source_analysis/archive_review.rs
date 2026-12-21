//! File-local tar archive bindings and visible pre-extraction checks.
use super::syntax::{
    python_calls::{Python, Target},
    review::View,
};
use anyhow::{Context, Result};
use std::collections::{BTreeMap, BTreeSet};
use tree_sitter::Node;

#[derive(Clone, Copy)]
enum Action<'a> {
    Validated,
    Assigned(Node<'a>),
}

type Block<'a> = BTreeMap<&'a str, Vec<(usize, Action<'a>)>>;

/// Build the Python binding index only for an actual extractall call.
/// Each relevant statement list is indexed once, even for many extractions.
#[derive(Default)]
pub(crate) struct Checks<'a> {
    bindings: Option<Python<'a>>,
    blocks: BTreeMap<usize, Block<'a>>,
}

impl<'a> Checks<'a> {
    pub(crate) fn unchecked(&mut self, view: &View<'a>, call: Node<'a>) -> Result<bool> {
        let function = view.unparen(
            call.child_by_field_name("function")
                .context("Missing Python callee")?,
        )?;
        let Some(receiver) = method(view, function, "extractall") else {
            return Ok(false);
        };
        let receiver = view.unparen(receiver)?;
        if self.bindings.is_none() {
            self.bindings = Some(Python::for_archives(view)?);
        }
        let bindings = self.bindings.as_ref().context("Missing archive bindings")?;
        if bindings.archive_value(view, receiver)? != Target::TarArchive {
            return Ok(false);
        }
        let mut members = None;
        for (i, arg) in arguments(view, call)?.into_iter().enumerate() {
            if arg.kind() != "keyword_argument" {
                if i == 1 {
                    members = Some(view.unparen(arg)?);
                }
                continue;
            }
            let key = arg
                .child_by_field_name("name")
                .context("Missing Python keyword")?;
            let value = view.unparen(
                arg.child_by_field_name("value")
                    .context("Missing Python keyword value")?,
            )?;
            match view.text(key) {
                "filter" if data_filter(view, bindings, value)? => return Ok(false),
                "members" => members = Some(value),
                _ => (),
            }
        }
        if let Some(mut selected) = members.filter(|n| n.kind() != "none") {
            if selected.kind() == "identifier" {
                match self.prior(view, call, view.text(selected))? {
                    Some(Action::Validated) => return Ok(false),
                    Some(Action::Assigned(value)) => selected = view.unparen(value)?,
                    None => (),
                }
            }
            if checked_members(view, selected)? {
                return Ok(false);
            }
            if collection(view, selected) != Some(view.text(receiver)) {
                return Ok(true);
            }
        }
        Ok(receiver.kind() != "identifier"
            || !matches!(
                self.prior(view, call, view.text(receiver))?,
                Some(Action::Validated)
            ))
    }

    // Only a preceding sibling in an enclosing suite can guard the call.
    // A later assignment cancels an earlier check on the same spelling.
    fn prior(
        &mut self,
        view: &View<'a>,
        mut statement: Node<'a>,
        key: &str,
    ) -> Result<Option<Action<'a>>> {
        while let Some(owner) = statement.parent() {
            view.charge()?;
            if matches!(owner.kind(), "block" | "module") {
                let block = match self.blocks.entry(owner.id()) {
                    std::collections::btree_map::Entry::Vacant(slot) => {
                        slot.insert(index(view, owner)?)
                    }
                    std::collections::btree_map::Entry::Occupied(slot) => slot.into_mut(),
                };
                if let Some(actions) = block.get(key) {
                    let end = actions.partition_point(|(end, _)| *end <= statement.start_byte());
                    if let Some((_, action)) = actions[..end].last() {
                        return Ok(Some(*action));
                    }
                }
            }
            if matches!(
                owner.kind(),
                "function_definition" | "class_definition" | "lambda" | "module"
            ) {
                break;
            }
            statement = owner;
        }
        Ok(None)
    }
}

fn arguments<'a>(view: &View<'a>, call: Node<'a>) -> Result<Vec<Node<'a>>> {
    view.children(
        call.child_by_field_name("arguments")
            .context("Missing Python arguments")?,
    )
}

fn method<'a>(view: &View<'a>, function: Node<'a>, name: &str) -> Option<Node<'a>> {
    if function.kind() == "attribute"
        && view.text(function.child_by_field_name("attribute")?) == name
    {
        function.child_by_field_name("object")
    } else {
        None
    }
}

fn data_filter<'a>(view: &View<'a>, bindings: &Python<'a>, value: Node<'a>) -> Result<bool> {
    if value.kind() == "string" {
        let parts = view.children(value)?;
        return Ok(
            matches!(parts.as_slice(),[open,content,_] if content.kind()=="string_content" &&
            view.text(*content)=="data" && !view.text(*open).contains(['b','B','f','F'])),
        );
    }
    Ok(bindings.archive_value(view, value)? == Target::DataFilter)
}

fn statement_value<'a>(view: &View<'a>, node: Node<'a>) -> Result<Option<Node<'a>>> {
    if node.kind() == "expression_statement" {
        return Ok(view.children(node)?.first().copied());
    }
    Ok((!node.is_extra()).then_some(node))
}

fn function_name<'a>(view: &View<'a>, node: Node<'a>) -> Option<&'a str> {
    (node.kind() == "call")
        .then(|| node.child_by_field_name("function"))
        .flatten()
        .map(|f| view.text(f))
}

fn collection<'a>(view: &View<'a>, node: Node<'a>) -> Option<&'a str> {
    let target = match node.kind() {
        "identifier" => node,
        "call" => method(view, node.child_by_field_name("function")?, "getmembers")?,
        _ => return None,
    };
    (target.kind() == "identifier").then(|| view.text(target))
}

fn validates(name: &str) -> bool {
    matches!(
        name,
        "validate_members"
            | "validate_tar_members"
            | "check_members"
            | "check_tar_members"
            | "validate_archive_members"
    )
}

/// Checking a named list produced by this archive's getmembers() also covers
/// the archive, until either binding is replaced in the same suite.
fn validated<'a>(view: &View<'a>, block: &mut Block<'a>, key: &'a str, end: usize) -> Result<()> {
    if let Some(&(assigned, Action::Assigned(value))) = block.get(key).and_then(|v| v.last()) {
        let value = view.unparen(value)?;
        if value.kind() == "call"
            && let Some(archive) = collection(view, value)
            && archive != key
            && block
                .get(archive)
                .and_then(|v| v.last())
                .is_none_or(|(at, _)| *at < assigned)
        {
            block
                .entry(archive)
                .or_default()
                .push((end, Action::Validated));
        }
    }
    block.entry(key).or_default().push((end, Action::Validated));
    Ok(())
}

fn index<'a>(view: &View<'a>, owner: Node<'a>) -> Result<Block<'a>> {
    let mut block = Block::new();
    for child in view.children(owner)? {
        let Some(node) = statement_value(view, child)? else {
            continue;
        };
        let end = child.end_byte();
        if node.kind() == "assignment"
            && let (Some(left), Some(right)) = (
                node.child_by_field_name("left"),
                node.child_by_field_name("right"),
            )
            && left.kind() == "identifier"
        {
            block
                .entry(view.text(left))
                .or_default()
                .push((end, Action::Assigned(right)));
        } else if function_name(view, node).is_some_and(validates) {
            for arg in arguments(view, node)? {
                if let Some(key) = collection(view, view.unparen(arg)?) {
                    validated(view, &mut block, key, end)?;
                }
            }
        } else if node.kind() == "for_statement"
            && let Some(key) = node
                .child_by_field_name("right")
                .and_then(|list| collection(view, list))
            && member_guard(view, node)?
        {
            validated(view, &mut block, key, end)?;
        }
    }
    Ok(block)
}

fn checked_members<'a>(view: &View<'a>, value: Node<'a>) -> Result<bool> {
    if let Some(name) = function_name(view, value) {
        return Ok(validates(name)
            || matches!(
                name,
                "safe_members" | "validated_members" | "safe_tar_members" | "checked_members"
            ));
    }
    if !matches!(value.kind(), "list_comprehension" | "generator_expression") {
        return Ok(false);
    }
    let Some(body) = value.child_by_field_name("body") else {
        return Ok(false);
    };
    let body = view.unparen(body)?;
    if body.kind() != "identifier" {
        return Ok(false);
    }
    let mut saw_member = false;
    let mut checked = false;
    for child in view.children(value)? {
        if child.kind() == "for_in_clause" {
            if saw_member
                || !child
                    .child_by_field_name("left")
                    .is_some_and(|n| n.kind() == "identifier" && view.text(n) == view.text(body))
            {
                return Ok(false);
            }
            saw_member = true;
        }
        if child.kind() == "if_clause"
            && saw_member
            && let Some(&condition) = view.children(child)?.first()
            && path_check(view, condition, &[view.text(body)].into(), true)?
        {
            checked = true;
        }
    }
    Ok(checked)
}

fn member_guard<'a>(view: &View<'a>, node: Node<'a>) -> Result<bool> {
    let Some(name) = node
        .child_by_field_name("left")
        .filter(|n| n.kind() == "identifier")
    else {
        return Ok(false);
    };
    let body = node
        .child_by_field_name("body")
        .context("Missing member loop body")?;
    let mut related = BTreeSet::from([view.text(name)]);
    for child in view.children(body)? {
        let Some(check) = statement_value(view, child)? else {
            continue;
        };
        if check.kind() == "assignment"
            && let (Some(left), Some(right)) = (
                check.child_by_field_name("left"),
                check.child_by_field_name("right"),
            )
            && left.kind() == "identifier"
        {
            if mentions(view, right, &related)? {
                related.insert(view.text(left));
            } else {
                related.remove(view.text(left));
            }
        }
        if matches!(
            function_name(view, check),
            Some(
                "validate_member"
                    | "validate_tar_member"
                    | "validate_path"
                    | "check_member"
                    | "validate_member_path"
            )
        ) && mentions(view, check, &related)?
        {
            return Ok(true);
        }
        if check.kind() == "if_statement"
            && let (Some(condition), Some(reject)) = (
                check.child_by_field_name("condition"),
                check.child_by_field_name("consequence"),
            )
            && path_check(view, condition, &related, false)?
            && view
                .children(reject)?
                .last()
                .is_some_and(|n| matches!(n.kind(), "raise_statement" | "return_statement"))
        {
            return Ok(true);
        }
        if matches!(check.kind(), "break_statement" | "continue_statement") {
            break;
        }
        if check.kind() == "if_statement" {
            let mut pending = vec![check];
            while let Some(part) = pending.pop() {
                view.charge()?;
                if matches!(part.kind(), "continue_statement" | "break_statement") {
                    return Ok(false);
                }
                pending.extend(view.children(part)?);
            }
        }
    }
    Ok(false)
}

/// Accept a predicate only in the direction that retains the checked member.
/// In a comprehension a true predicate keeps the value. In a rejecting branch
/// a false condition keeps it. A bypassing alternative cannot establish a check.
fn path_check<'a>(
    view: &View<'a>,
    node: Node<'a>,
    related: &BTreeSet<&str>,
    keep: bool,
) -> Result<bool> {
    let mut pending = vec![(node, keep)];
    while let Some((expression, keep)) = pending.pop() {
        view.charge()?;
        let n = view.unparen(expression)?;
        match n.kind() {
            "not_operator" => {
                if let Some(arg) = n.child_by_field_name("argument") {
                    pending.push((arg, !keep));
                }
            }
            "boolean_operator" => {
                // Each retained value must meet both sides of an AND filter
                // or avoid both sides of an OR rejection.
                if n.child_by_field_name("operator")
                    .is_some_and(|op| op.kind() == if keep { "and" } else { "or" })
                {
                    pending.extend(view.children(n)?.into_iter().map(|item| (item, keep)));
                }
            }
            "comparison_operator" => {
                let parts = view.children(n)?;
                let ([left, right], Some(op)) =
                    (parts.as_slice(), n.child_by_field_name("operators"))
                else {
                    continue;
                };
                for (operand, other) in [(*left, *right), (*right, *left)] {
                    let operand = view.unparen(operand)?;
                    let other = view.unparen(other)?;
                    let equal = match op.kind() {
                        "==" | "is" => Some(keep),
                        "!=" | "is not" => Some(!keep),
                        _ => None,
                    };
                    if let Some(equal) = equal
                        && matches!(other.kind(), "true" | "false")
                    {
                        pending.push((operand, equal == (other.kind() == "true")));
                    }
                    if equal == Some(true)
                        && op.kind() != "is"
                        && op.kind() != "is not"
                        && function_name(view, operand) == Some("os.path.commonpath")
                        && mentions(view, operand, related)?
                    {
                        return Ok(true);
                    }
                    if unsafe_prefix(view, other)
                        && (equal == Some(false)
                            || matches!((op.kind(), keep), ("in", false) | ("not in", true)))
                        && mentions(view, operand, related)?
                    {
                        return Ok(true);
                    }
                }
            }
            "call" if predicate(view, n, related, keep)? => return Ok(true),
            _ => (),
        }
    }
    Ok(false)
}

fn unsafe_prefix(view: &View<'_>, node: Node<'_>) -> bool {
    node.kind() == "string"
        && matches!(
            view.text(node).trim_matches(['\'', '"']),
            ".." | "../" | "/" | "\\\\" | "..\\\\"
        )
}

fn predicate<'a>(
    view: &View<'a>,
    node: Node<'a>,
    related: &BTreeSet<&str>,
    keep: bool,
) -> Result<bool> {
    match function_name(view, node) {
        Some(
            "safe"
            | "is_safe"
            | "is_safe_member"
            | "is_safe_path"
            | "is_within_directory"
            | "is_safe_tar_member",
        ) if keep => return mentions(view, node, related),
        Some("os.path.isabs" | "posixpath.isabs") if !keep => {
            return mentions(view, node, related);
        }
        _ => (),
    }
    let Some(function) = node.child_by_field_name("function") else {
        return Ok(false);
    };
    let (Some(attr), Some(object)) = (
        function.child_by_field_name("attribute"),
        function.child_by_field_name("object"),
    ) else {
        return Ok(false);
    };
    if !mentions(view, object, related)? {
        return Ok(false);
    }
    Ok(match view.text(attr) {
        "is_relative_to" => keep,
        "is_absolute" => !keep,
        "startswith" => {
            let args = arguments(view, node)?;
            let [arg] = args.as_slice() else {
                return Ok(false);
            };
            let arg = view.unparen(*arg)?;
            if keep {
                // The retained value must start inside the chosen destination.
                matches!(
                    arg.kind(),
                    "identifier" | "binary_operator" | "call" | "attribute"
                )
            } else {
                unsafe_prefix(view, arg)
                    || (arg.kind() == "tuple"
                        && view
                            .children(arg)?
                            .iter()
                            .any(|&item| unsafe_prefix(view, item)))
            }
        }
        _ => false,
    })
}

fn mentions<'a>(view: &View<'a>, node: Node<'a>, names: &BTreeSet<&str>) -> Result<bool> {
    let mut pending = vec![node];
    while let Some(n) = pending.pop() {
        view.charge()?;
        if n.kind() == "identifier"
            && names.contains(view.text(n))
            && !n.parent().is_some_and(|owner| match owner.kind() {
                "attribute" => owner.child_by_field_name("attribute") == Some(n),
                "keyword_argument" => owner.child_by_field_name("name") == Some(n),
                _ => false,
            })
        {
            return Ok(true);
        }
        pending.extend(view.children(n)?);
    }
    Ok(false)
}
