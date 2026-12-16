//! Bounded syntax evidence for language review signals, including executable interpolations.
use anyhow::{Context, Result, ensure};
use std::{
    cell::Cell,
    collections::BTreeSet,
    ops::{ControlFlow, Range},
    sync::Arc,
    time::Instant,
};
use tree_sitter::{Language, Node, ParseOptions, Parser, Tree};

pub(crate) const MAX_BYTES: usize = 4 * 1024 * 1024;
pub(crate) const MAX_WORK: usize = 200_000;

/// Preorder positions are stable across clones of an immutable tree. Never
/// store a borrowed node or a caller's selection of changed lines in the cache.
type Position = (&'static str, usize);

#[derive(Clone)]
pub(crate) struct Parsed {
    pub tree: Tree,
    native_positions: Option<Arc<[Position]>>,
}

impl Parsed {
    pub(super) fn new(tree: Tree, language: &str, deadline: Instant) -> Result<Self> {
        let native_positions = matches!(language, "c" | "cpp")
            .then(|| native_positions(&tree, deadline))
            .transpose()?;
        Ok(Self {
            tree,
            native_positions,
        })
    }

    pub(super) fn index_bytes(&self) -> usize {
        self.native_positions
            .as_deref()
            .map_or(0, std::mem::size_of_val)
    }

    pub fn native_positions(&self) -> Result<&[Position]> {
        self.native_positions
            .as_deref()
            .context("Missing native syntax positions")
    }
}

fn native_positions(tree: &Tree, deadline: Instant) -> Result<Arc<[Position]>> {
    let mut positions = Vec::new();
    let mut cursor = tree.walk();
    loop {
        ensure!(
            Instant::now() < deadline,
            "Native syntax traversal exceeded its budget"
        );
        ensure!(
            positions.len() < MAX_WORK,
            "Native syntax exceeds {MAX_WORK} nodes"
        );
        let kind = cursor.node().kind();
        positions.push((kind, cursor.descendant_index()));
        // Count the outer literal but skip its contents and documentation.
        if !matches!(
            kind,
            "comment" | "string_literal" | "raw_string_literal" | "char_literal"
        ) && cursor.goto_first_child()
        {
            continue;
        }
        loop {
            if cursor.goto_next_sibling() {
                break;
            }
            if !cursor.goto_parent() {
                return Ok(positions.into());
            }
        }
    }
}

pub(crate) fn parse(bytes: &[u8], language: &str, path: &str, deadline: Instant) -> Result<Tree> {
    let tree = parse_tree(bytes, language, path, deadline)?;
    ensure!(
        !tree.root_node().has_error(),
        "Source syntax could not be parsed completely: {path}"
    );
    Ok(tree)
}

/// Only the comparison rule may recover Bash's missing `]]` node when both
/// closing characters exist as unquoted words glued to the preceding operand.
pub(crate) fn parse_shell_comparisons(
    bytes: &[u8],
    path: &str,
    deadline: Instant,
) -> Result<(Tree, usize)> {
    let tree = parse_tree(bytes, "shell", path, deadline)?;
    let mut work = 0;
    if tree.root_node().has_error() {
        let view = View::new(&tree, bytes, &BTreeSet::new(), deadline)?;
        for &node in &view.nodes {
            view.charge()?;
            if node.is_error() || node.is_missing() {
                ensure!(
                    recoverable_closing_test(node, &view)?,
                    "Source syntax could not be parsed completely: {path}"
                );
            }
        }
        work = view.work.get();
    }
    Ok((tree, work))
}

fn recoverable_closing_test(node: Node<'_>, view: &View<'_>) -> Result<bool> {
    let bytes = view.bytes;
    if !node.is_missing() || node.kind() != "]]" {
        return Ok(false);
    }
    let Some(test) = node
        .parent()
        .filter(|parent| parent.kind() == "test_command")
    else {
        return Ok(false);
    };
    let end = node.start_byte();
    if end < test.start_byte() + 5 || bytes.get(end - 2..end) != Some(b"]]") {
        return Ok(false);
    }
    if bytes[end - 3].is_ascii_whitespace() {
        return Ok(false);
    }
    // A word can contain an escaped bracket. Only an even backslash run leaves
    // the first closing bracket unquoted; charge this scan to the same budget.
    let mut unescaped = end - 2;
    while unescaped > test.start_byte() && bytes[unescaped - 1] == b'\\' {
        view.charge()?;
        unescaped -= 1;
    }
    if !(end - 2 - unescaped).is_multiple_of(2) {
        return Ok(false);
    }
    Ok((end - 2..end).all(|offset| {
        test.descendant_for_byte_range(offset, offset + 1)
            .is_some_and(|leaf| leaf.kind() == "word" && !leaf.has_error())
    }))
}

fn parse_tree(bytes: &[u8], language: &str, path: &str, deadline: Instant) -> Result<Tree> {
    ensure!(
        bytes.len() <= MAX_BYTES,
        "Review source exceeds 4 MiB: {path}"
    );
    std::str::from_utf8(bytes).context("Review source is not UTF-8")?;
    ensure!(
        Instant::now() < deadline,
        "Syntax review exceeded its deadline"
    );
    parse_grammar(bytes, language, path, deadline)
}

/// Both review and entity extraction parse the same validated UTF-8 input.
pub(super) fn parse_grammar(
    bytes: &[u8],
    language: &str,
    path: &str,
    deadline: Instant,
) -> Result<Tree> {
    let grammar: Language = match language {
        "java" => tree_sitter_java::LANGUAGE.into(),
        "python" => tree_sitter_python::LANGUAGE.into(),
        "go" => tree_sitter_go::LANGUAGE.into(),
        "rust" => tree_sitter_rust::LANGUAGE.into(),
        "c" => tree_sitter_c::LANGUAGE.into(),
        "cpp" => tree_sitter_cpp::LANGUAGE.into(),
        "shell" => tree_sitter_bash::LANGUAGE.into(),
        "typescript" if path.ends_with(".tsx") || path.ends_with(".jsx") => {
            tree_sitter_typescript::LANGUAGE_TSX.into()
        }
        "typescript" => tree_sitter_typescript::LANGUAGE_TYPESCRIPT.into(),
        _ => anyhow::bail!("Unsupported syntax review language: {language}"),
    };
    let mut parser = Parser::new();
    parser.set_language(&grammar)?;
    let mut parse = |input: &[u8]| -> Result<Tree> {
        let mut progress = |_: &tree_sitter::ParseState| {
            if Instant::now() >= deadline {
                ControlFlow::Break(())
            } else {
                ControlFlow::Continue(())
            }
        };
        parser
            .parse_with_options(
                &mut |offset, _| &input[offset..],
                None,
                Some(ParseOptions::new().progress_callback(&mut progress)),
            )
            .context("Syntax review exceeded its deadline")
    };
    let mut tree = parse(bytes)?;
    if language == "java" && tree.root_node().has_error() {
        tree = super::java_annotations::recover_split_keyword(tree, bytes, deadline, parse)?;
    }
    ensure!(
        Instant::now() < deadline,
        "Syntax review exceeded its deadline"
    );
    Ok(tree)
}

pub(crate) struct View<'a> {
    pub nodes: Vec<Node<'a>>,
    pub bytes: &'a [u8],
    changed: Vec<Range<usize>>,
    deadline: Instant,
    work: Cell<usize>,
}

impl<'a> View<'a> {
    /// Reuse the charged lexical helpers on declarations already gathered
    /// during structure extraction, without walking the entire tree twice.
    pub(super) fn for_bindings(bytes: &'a [u8], deadline: Instant) -> Self {
        Self {
            nodes: Vec::new(),
            bytes,
            changed: Vec::new(),
            deadline,
            work: Cell::new(0),
        }
    }

    pub fn new(
        tree: &'a Tree,
        bytes: &'a [u8],
        lines: &BTreeSet<usize>,
        deadline: Instant,
    ) -> Result<Self> {
        Self::for_kinds(tree, bytes, lines, deadline, 0, &[])
    }

    /// Empty `kinds` keeps the full context for binding and Shell rules.
    /// Otherwise only candidates and their changed leaves are needed. Charge
    /// each discarded node's matching step here to preserve the work limit.
    pub fn for_kinds(
        tree: &'a Tree,
        bytes: &'a [u8],
        lines: &BTreeSet<usize>,
        deadline: Instant,
        work: usize,
        kinds: &[&str],
    ) -> Result<Self> {
        Self::scan_until(tree, bytes, lines, deadline, work, kinds, |_, _| false)
    }

    /// The stopping node is visited and charged, but not retained. Only a
    /// caller with a proved scope boundary may stop before the end of input.
    pub(super) fn scan_until(
        tree: &'a Tree,
        bytes: &'a [u8],
        lines: &BTreeSet<usize>,
        deadline: Instant,
        work: usize,
        kinds: &[&str],
        stop: impl FnMut(Node<'a>, &tree_sitter::TreeCursor<'a>) -> bool,
    ) -> Result<Self> {
        let mut view = Self::for_bindings(bytes, deadline);
        view.work.set(work);
        view.append_from(tree.root_node(), lines, kinds, stop)?;
        Ok(view)
    }

    /// Retain the original parent links even when the selection starts at
    /// a complete statement. Callers append edited statements in source order.
    pub(super) fn append_from(
        &mut self,
        root: Node<'a>,
        lines: &BTreeSet<usize>,
        kinds: &[&str],
        mut stop: impl FnMut(Node<'a>, &tree_sitter::TreeCursor<'a>) -> bool,
    ) -> Result<()> {
        let mut cursor = root.walk();
        let mut next_line = lines.first().copied();
        let mut candidate_end = 0;
        loop {
            let node = cursor.node();
            let kind = node.kind();
            let comment = matches!(kind, "comment" | "line_comment" | "block_comment");
            let keep = kinds.is_empty() || kinds.contains(&kind);
            self.charge_steps(1 + usize::from(!keep && !comment))?;
            if stop(node, &cursor) {
                return Ok(());
            }
            if !comment {
                if keep {
                    self.nodes.push(node);
                    // Preorder visits nested candidates before leaving the outer one.
                    candidate_end = candidate_end.max(node.end_byte());
                }
                // Interpolations can contain candidates even outside a selected subtree.
                if cursor.goto_first_child() {
                    continue;
                }
                if next_line.is_some() && node.start_byte() < candidate_end {
                    let start = node.start_position().row + 1;
                    // Leaves arrive in source order. Seek only when we pass
                    // the current line, reusing it across tokens and skipping
                    // arbitrarily long runs of comments or whitespace.
                    if next_line.is_some_and(|line| line < start) {
                        next_line = lines.range(start..).next().copied();
                    }
                    let end = node.end_position();
                    if next_line.is_some_and(|line| line <= end.row + usize::from(end.column != 0))
                        && node.start_byte() < node.end_byte()
                    {
                        self.changed.push(node.byte_range());
                    }
                }
            }
            loop {
                if cursor.goto_next_sibling() {
                    break;
                }
                if !cursor.goto_parent() {
                    return Ok(());
                }
            }
        }
    }

    pub fn charge(&self) -> Result<()> {
        self.charge_steps(1)
    }

    pub(super) fn charge_steps(&self, steps: usize) -> Result<()> {
        ensure!(
            Instant::now() < self.deadline,
            "Syntax review exceeded its deadline"
        );
        let work = self.work.get() + steps;
        self.work.set(work);
        ensure!(
            work <= MAX_WORK,
            "Syntax review exceeds {MAX_WORK} node/work steps"
        );
        Ok(())
    }

    pub fn text(&self, node: Node<'_>) -> &'a str {
        std::str::from_utf8(&self.bytes[node.byte_range()])
            .expect("validated UTF-8 syntax boundaries")
    }

    pub fn changed(&self, range: Range<usize>) -> bool {
        let index = self
            .changed
            .partition_point(|token| token.end <= range.start);
        self.changed
            .get(index)
            .is_some_and(|token| token.start < range.end)
    }

    /// Java and Python factories must have exactly one return expression.
    /// Stop on a second statement without materializing a long function body.
    pub fn single_return(&self, body: Node<'a>) -> Result<Option<Node<'a>>> {
        let only_child = |node: Node<'a>| -> Result<Option<Node<'a>>> {
            let mut found = None;
            for child in node.named_children(&mut node.walk()) {
                self.charge()?;
                if !child.is_extra() && found.replace(child).is_some() {
                    return Ok(None);
                }
            }
            Ok(found)
        };
        let Some(ret) = only_child(body)?.filter(|n| n.kind() == "return_statement") else {
            return Ok(None);
        };
        only_child(ret)?
            .map(|value| self.unparen(value))
            .transpose()
    }

    pub fn children(&self, node: Node<'a>) -> Result<Vec<Node<'a>>> {
        let mut cursor = node.walk();
        let mut children = Vec::new();
        for child in node.named_children(&mut cursor) {
            self.charge()?;
            if !child.is_extra() {
                children.push(child);
            }
        }
        Ok(children)
    }

    pub fn ancestor(&self, mut node: Node<'a>, kinds: &[&str]) -> Result<Option<Node<'a>>> {
        while let Some(parent) = node.parent() {
            self.charge()?;
            if kinds.contains(&parent.kind()) {
                return Ok(Some(parent));
            }
            node = parent;
        }
        Ok(None)
    }

    pub fn unparen(&self, mut node: Node<'a>) -> Result<Node<'a>> {
        while node.kind() == "parenthesized_expression" {
            self.charge()?;
            let Some(child) = self.children(node)?.first().copied() else {
                break;
            };
            node = child;
        }
        Ok(node)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    #[test]
    fn candidates_preserve_nested_changed_tokens_and_the_full_work_budget() {
        let deadline = Instant::now() + Duration::from_secs(10);
        let bytes = b"const a = 1;\nconst b = `${first == (\n second != third\n // comment\n ) + last}`;\ndebugger;\n";
        let tree = parse(bytes, "typescript", "a.ts", deadline).unwrap();
        let kinds = ["binary_expression", "debugger_statement"];
        for line in 1..=6 {
            let lines = BTreeSet::from([line]);
            let all = View::new(&tree, bytes, &lines, deadline).unwrap();
            let selected = View::for_kinds(&tree, bytes, &lines, deadline, 0, &kinds).unwrap();
            let expected: Vec<_> = all
                .nodes
                .iter()
                .copied()
                .filter(|node| kinds.contains(&node.kind()))
                .collect();
            assert_eq!(expected.len(), 4);
            assert_eq!(selected.nodes, expected);
            for node in expected {
                for offset in node.byte_range() {
                    let token = offset..offset + 1;
                    assert_eq!(
                        selected.changed(token.clone()),
                        all.changed(token),
                        "line {line}, byte {offset}"
                    );
                }
            }
            assert_eq!(selected.changed(0..bytes.len()), !matches!(line, 1 | 4));
        }

        let lines = BTreeSet::new();
        let all = View::new(&tree, bytes, &lines, deadline).unwrap();
        let remaining = MAX_WORK - all.work.get() - all.nodes.len();
        for filter in [&[][..], &kinds, &["absent"]] {
            let run = |work| -> Result<()> {
                let view = View::for_kinds(&tree, bytes, &lines, deadline, work, filter)?;
                for _ in &view.nodes {
                    view.charge()?;
                }
                Ok(())
            };
            run(remaining).unwrap();
            assert!(
                run(remaining + 1)
                    .unwrap_err()
                    .to_string()
                    .contains("node/work")
            );
        }
    }
}
