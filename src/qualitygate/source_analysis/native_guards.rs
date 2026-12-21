//! Guard facts apply only to the branch, short-circuit operand or remainder
//! of the block reached after a rejecting branch. Nested scopes expire by byte.
use super::{
    native_records::Types,
    native_review::{arguments, call_name, method, operand, operator},
    syntax::review::View,
};
use anyhow::{Context, Result};
use std::{collections::BTreeMap, ops::Range};
use tree_sitter::Node;

#[derive(Clone, Copy, Eq, PartialEq, Ord, PartialOrd)]
enum Bound<'a> {
    Nonzero(&'a str),
    Nonempty(&'a str),
    AtLeast(&'a str, &'a str),
}

#[derive(Default)]
pub(crate) struct Guards<'a> {
    bounds: BTreeMap<Bound<'a>, Vec<(usize, Range<usize>)>>,
    // The traversal is preorder. A store takes effect after its right-hand
    // side, so "if (len) len = len - 1" still sees the original guard.
    pending: Vec<(usize, &'a str)>,
    writes: BTreeMap<&'a str, usize>,
}

impl<'a> Guards<'a> {
    pub fn write(&mut self, view: &View<'_>, key: &'a str, node: Node<'a>) -> Result<()> {
        if self.bounds.is_empty() {
            return Ok(());
        }
        // A for loop's step appears before its body in the tree but runs
        // after the body and before reevaluating the condition.
        if node.parent().is_some_and(|p| {
            p.kind() == "for_statement" && p.child_by_field_name("update") == Some(node)
        }) {
            return Ok(());
        }
        self.apply_writes(view, node.start_byte())?;
        self.pending.push((node.end_byte(), key));
        Ok(())
    }

    fn apply_writes(&mut self, view: &View<'_>, offset: usize) -> Result<()> {
        // Pending writes are nested. A containing assignment never
        // completes before its nested stores.
        while self.pending.last().is_some_and(|(end, _)| *end <= offset) {
            view.charge()?;
            if let Some((end, key)) = self.pending.pop() {
                let last = self.writes.entry(key).or_default();
                *last = (*last).max(end);
            }
        }
        Ok(())
    }

    fn applies(
        &mut self,
        view: &View<'_>,
        fact: Bound<'a>,
        after: usize,
        offset: usize,
    ) -> Result<bool> {
        if let Some(entries) = self.bounds.get_mut(&fact) {
            // The cursor never moves backwards. Drop expired branches once,
            // even if thousands of sibling guards use the same variable.
            while entries.last().is_some_and(|(_, range)| range.end <= offset) {
                view.charge()?;
                entries.pop();
            }
            for (guard, range) in entries.iter().rev() {
                view.charge()?;
                if *guard >= after && range.contains(&offset) {
                    return Ok(true);
                }
            }
        }
        Ok(false)
    }

    pub fn checked(
        &mut self,
        view: &View<'_>,
        key: &'a str,
        origin: Node<'_>,
        usage: Node<'_>,
    ) -> Result<bool> {
        self.applies(
            view,
            Bound::Nonzero(key),
            origin.end_byte(),
            usage.start_byte(),
        )
    }

    pub fn observe(&mut self, view: &View<'a>, node: Node<'a>) -> Result<()> {
        let (condition, consequence, alternative) = match node.kind() {
            "if_statement" | "while_statement" | "for_statement" | "conditional_expression" => {
                let Some(condition) = node.child_by_field_name("condition") else {
                    return Ok(());
                };
                let Some(yes) = node
                    .child_by_field_name("consequence")
                    .or_else(|| node.child_by_field_name("body"))
                else {
                    return Ok(());
                };
                let no = node.child_by_field_name("alternative");
                if node.kind() == "if_statement"
                    && let Some(block) = node.parent().filter(|n| n.kind() == "compound_statement")
                {
                    let remainder = node.end_byte()..block.end_byte();
                    if exits(view, yes)? {
                        self.add(view, condition, false, remainder)?;
                    } else if let Some(other) = no
                        && exits(view, other)?
                    {
                        self.add(view, condition, true, remainder)?;
                    }
                }
                (condition, yes.byte_range(), no.map(|n| n.byte_range()))
            }
            "binary_expression" => {
                let op = operator(view, node);
                if !matches!(op, "&&" | "||") {
                    return Ok(());
                }
                let (Some(lhs), Some(rhs)) = (
                    node.child_by_field_name("left"),
                    node.child_by_field_name("right"),
                ) else {
                    return Ok(());
                };
                return self.add(view, lhs, op == "&&", rhs.byte_range());
            }
            _ => return Ok(()),
        };
        self.add(view, condition, true, consequence)?;
        if let Some(no) = alternative {
            self.add(view, condition, false, no)?
        }
        Ok(())
    }

    fn add(
        &mut self,
        view: &View<'a>,
        root: Node<'a>,
        truth: bool,
        region: Range<usize>,
    ) -> Result<()> {
        let mut pending = vec![(root, truth)];
        while let Some((condition, truth)) = pending.pop() {
            view.charge()?;
            let node = operand(view, condition)?;
            let mut record = |bound| {
                self.bounds
                    .entry(bound)
                    .or_default()
                    .push((node.end_byte(), region.clone()));
            };
            match node.kind() {
                "identifier" | "field_expression" if truth => {
                    record(Bound::Nonzero(view.text(node)))
                }
                "assignment_expression" if truth && operator(view, node) == "=" => {
                    if let Some(left) = node.child_by_field_name("left") {
                        record(Bound::Nonzero(view.text(view.unparen(left)?)));
                    }
                }
                "unary_expression" if operator(view, node) == "!" => {
                    if let Some(arg) = node.child_by_field_name("argument") {
                        pending.push((arg, !truth))
                    }
                }
                "call_expression" => {
                    if matches!(
                        call_name(view, node)?,
                        Some("likely" | "unlikely" | "__builtin_expect")
                    ) && let Some(&arg) = arguments(view, node)?.first()
                    {
                        pending.push((arg, truth));
                    }
                    if let Some((receiver, name)) = method(view, node)? {
                        if name == "empty" && !truth {
                            record(Bound::Nonempty(receiver))
                        }
                        if matches!(name, "size" | "length") && truth {
                            record(Bound::Nonempty(receiver))
                        }
                    }
                }
                "binary_expression" => {
                    let (Some(left), Some(right)) = (
                        node.child_by_field_name("left"),
                        node.child_by_field_name("right"),
                    ) else {
                        continue;
                    };
                    let op = operator(view, node);
                    if (op == "&&" && truth) || (op == "||" && !truth) {
                        pending.push((left, truth));
                        pending.push((right, truth));
                        continue;
                    }
                    let op = if truth {
                        op
                    } else {
                        match op {
                            "==" => "!=",
                            "!=" => "==",
                            ">" => "<=",
                            "<" => ">=",
                            ">=" => "<",
                            "<=" => ">",
                            _ => continue,
                        }
                    };
                    let (left, right) = (operand(view, left)?, operand(view, right)?);
                    let (a, b) = (view.text(left), view.text(right));
                    if matches!(op, ">" | ">=" | "==") {
                        record(Bound::AtLeast(a, b))
                    }
                    if matches!(op, "<" | "<=" | "==") {
                        record(Bound::AtLeast(b, a))
                    }
                    let positive =
                        if (matches!(op, "!=" | ">") && zero(b)) || (op == ">=" && one(b)) {
                            Some(left)
                        } else if (matches!(op, "!=" | "<") && zero(a)) || (op == "<=" && one(a)) {
                            Some(right)
                        } else {
                            None
                        };
                    if let Some(arg) = positive {
                        if arg.kind() == "assignment_expression" && operator(view, arg) == "=" {
                            pending.push((arg, true));
                        } else {
                            record(Bound::Nonzero(view.text(arg)));
                        }
                        if let Some((key, "size" | "length")) = method(view, arg)? {
                            record(Bound::Nonempty(key));
                        }
                    }
                }
                _ => (),
            }
        }
        Ok(())
    }

    pub fn unchecked_difference(
        &mut self,
        view: &View<'a>,
        node: Node<'a>,
        types: &Types<'a>,
    ) -> Result<bool> {
        if operator(view, node) != "-" || !view.changed(node.byte_range()) {
            return Ok(false);
        }
        let raw = view.unparen(
            node.child_by_field_name("left")
                .context("Missing subtraction operand")?,
        )?;
        if raw.kind() == "cast_expression"
            && raw.child_by_field_name("type").is_some_and(|t| {
                matches!(
                    view.text(t),
                    "int"
                        | "long"
                        | "long long"
                        | "signed"
                        | "ssize_t"
                        | "ptrdiff_t"
                        | "int32_t"
                        | "int64_t"
                )
            })
        {
            return Ok(false);
        }
        let left = operand(view, raw)?;
        let right = operand(
            view,
            node.child_by_field_name("right")
                .context("Missing subtraction operand")?,
        )?;
        let offset = node.start_byte();
        let (a, b) = (view.text(left), view.text(right));
        if a == b || zero(b) {
            return Ok(false);
        }
        self.apply_writes(view, offset)?;
        let container = method(view, left)?.filter(|(_, name)| matches!(*name, "size" | "length"));
        let after = |key: &str| {
            let decl = types.get(key, offset).map_or(0, |d| d.name.start_byte());
            self.writes.get(key).copied().unwrap_or_default().max(decl)
        };
        let lhs = after(container.map_or(a, |(receiver, _)| receiver));
        let latest = lhs.max(after(b));
        if self.applies(view, Bound::AtLeast(a, b), latest, offset)? {
            return Ok(false);
        }
        if let Some((receiver, _)) = container {
            return Ok(one(b) && !self.applies(view, Bound::Nonempty(receiver), lhs, offset)?);
        }
        let name = match left.kind() {
            "field_expression" => left.child_by_field_name("field").map(|n| view.text(n)),
            "identifier" => Some(a),
            _ => None,
        };
        let Some(name) = name else { return Ok(false) };
        let decl = types
            .get(name, offset)
            .filter(|_| left.kind() == "identifier");
        let unsigned = if let Some(decl) = decl {
            let ty = view.text(decl.spec);
            !decl.pointer
                && (ty.contains("unsigned")
                    || matches!(
                        ty,
                        "size_t"
                            | "uintptr_t"
                            | "uint8_t"
                            | "uint16_t"
                            | "uint32_t"
                            | "uint64_t"
                            | "uint"
                            | "u32"
                            | "u64"
                    ))
        } else {
            matches!(name, "len" | "length" | "size" | "count")
                || ["_len", "_length", "_size"]
                    .iter()
                    .any(|s| name.ends_with(s))
        };
        Ok(unsigned && (!one(b) || !self.applies(view, Bound::Nonzero(a), lhs, offset)?))
    }
}

fn exits<'a>(view: &View<'a>, node: Node<'a>) -> Result<bool> {
    let mut end = node;
    while matches!(end.kind(), "compound_statement" | "else_clause") {
        let Some(&last) = view.children(end)?.last() else {
            return Ok(false);
        };
        end = last;
    }
    if end.kind() == "expression_statement"
        && let Some(&call) = view.children(end)?.first()
    {
        return Ok(matches!(
            call_name(view, call)?,
            Some("exit" | "_Exit" | "_exit" | "abort" | "terminate")
        ));
    }
    Ok(matches!(
        end.kind(),
        "return_statement"
            | "throw_statement"
            | "continue_statement"
            | "break_statement"
            | "goto_statement"
    ))
}

fn zero(text: &str) -> bool {
    matches!(text, "0" | "0u" | "0U" | "NULL" | "nullptr")
}
fn one(text: &str) -> bool {
    matches!(text, "1" | "1u" | "1U" | "1ul" | "1UL" | "1ULL")
}
