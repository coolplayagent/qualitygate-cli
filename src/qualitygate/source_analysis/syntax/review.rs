//! Bounded syntax evidence for language review signals, including executable interpolations.
use anyhow::{Context, Result, ensure};
use std::{
    cell::Cell,
    collections::{BTreeMap, BTreeSet},
    ops::{ControlFlow, Range},
    sync::{Arc, LazyLock, OnceLock},
    time::Instant,
};
use tree_sitter::{Language, Node, ParseOptions, Parser, Tree};

pub(crate) const MAX_BYTES: usize = 4 * 1024 * 1024;
pub(crate) const MAX_WORK: usize = 200_000;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum CallTarget {
    Evaluate,
    Dialog,
    Mktemp,
    Function,
    StringTimer,
}

/// One resolved call in an exact edit selection. These facts contain
/// neither rule settings nor a verdict.
#[derive(Debug)]
pub(crate) struct ChangedCall {
    pub target: CallTarget,
    pub kind: &'static str,
    pub bytes: Range<usize>,
    pub lines: crate::domain::Range,
}

pub(crate) fn lines(node: Node<'_>) -> crate::domain::Range {
    let end = node.end_position();
    crate::domain::Range {
        start_line: node.start_position().row + 1,
        end_line: end.row + usize::from(end.column != 0),
    }
}

/// File-local syntax selected by one exact edit. This contains no rule
/// configuration, diagnostics, macro verdicts, or references into a tree.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum NativeTarget {
    Goto,
    Conversion,
    Launch,
    ReinterpretCast,
    ConstCast,
    DeleteThis,
    NullMacro,
    SmartPointer,
    UsingNamespace,
    ObjectMacro,
}

pub(crate) struct NativeSite {
    pub anchor: Range<usize>,
    pub anchor_kind: &'static str,
    pub lines: crate::domain::Range,
    pub kind: &'static str,
    pub definition: Option<MacroDefinition>,
}

pub(crate) struct MacroDefinition {
    pub value: Range<usize>,
    pub token_steps: usize,
    pub changed: bool,
}

#[derive(Default)]
pub(crate) struct NativeSelection {
    pub token_steps: usize,
    pub sites: Vec<NativeSite>,
}

#[derive(Default)]
pub(crate) struct NativeFacts {
    pub visited: usize,
    pub groups: [NativeSelection; NativeTarget::ObjectMacro as usize + 1],
}

impl NativeFacts {
    pub(super) fn retained_bytes(&self) -> usize {
        std::mem::size_of::<Self>()
            + self
                .groups
                .iter()
                .map(|group| group.sites.capacity())
                .sum::<usize>()
                * std::mem::size_of::<NativeSite>()
    }
}

/// Preorder positions are stable across clones of an immutable tree. Never
/// store a borrowed node or a caller's selection of changed lines in the cache.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum NativeKind {
    CallOrCast,
    Goto,
    Delete,
    New,
    Null,
    Macro,
    Using,
}

impl NativeKind {
    pub const ALL: [Self; 7] = [
        Self::CallOrCast,
        Self::Goto,
        Self::Delete,
        Self::New,
        Self::Null,
        Self::Macro,
        Self::Using,
    ];

    pub fn of(kind: &str) -> Option<Self> {
        Some(match kind {
            // C++ can parse a parenthesized qualified call as a cast.
            "call_expression" | "cast_expression" => Self::CallOrCast,
            "goto_statement" => Self::Goto,
            "delete_expression" => Self::Delete,
            "new_expression" => Self::New,
            "null" => Self::Null,
            "preproc_def" => Self::Macro,
            "using_declaration" => Self::Using,
            _ => return None,
        })
    }
}

#[derive(Default)]
pub(crate) struct NativePositions {
    pub visited: usize,
    indices: [Vec<usize>; NativeKind::Using as usize + 1],
}

impl NativePositions {
    pub fn for_kind(&self, kind: NativeKind) -> &[usize] {
        &self.indices[kind as usize]
    }
}

#[derive(Clone)]
pub(crate) struct Parsed {
    pub tree: Tree,
    native_positions: Option<Arc<OnceLock<NativePositions>>>,
}

impl Parsed {
    pub(super) fn new(tree: Tree, language: &str, deadline: Instant) -> Result<Self> {
        ensure!(
            Instant::now() < deadline,
            "Syntax review exceeded its deadline"
        );
        Ok(Self {
            tree,
            native_positions: matches!(language, "c" | "cpp").then(Arc::default),
        })
    }

    /// Charge the index before retaining a tree even when it is first used
    /// by a language-syntax check. Each node occupies at most one group.
    pub(super) fn index_bytes(&self) -> usize {
        if self.native_positions.is_none() {
            return 0;
        }
        let count = self.tree.root_node().descendant_count().min(MAX_WORK);
        std::mem::size_of::<OnceLock<NativePositions>>()
            + (count * 2 + NativeKind::ALL.len() * 4) * std::mem::size_of::<usize>()
    }

    /// Only the native-syntax selectors need this second traversal. Competing
    /// readers may compute it twice. Publish only a complete, reusable index.
    pub fn native_positions(&self, deadline: Instant) -> Result<&NativePositions> {
        ensure!(
            Instant::now() < deadline,
            "Native syntax traversal exceeded its budget"
        );
        let index = self
            .native_positions
            .as_ref()
            .context("Missing native syntax positions")?;
        if index.get().is_none() {
            let complete = native_positions(&self.tree, deadline)?;
            let _ = index.set(complete);
        }
        ensure!(
            Instant::now() < deadline,
            "Native syntax traversal exceeded its budget"
        );
        index.get().context("Missing native syntax index")
    }
}

#[derive(Clone, Copy)]
enum NativeStep {
    Descend,
    SkipChildren,
    Record(NativeKind),
}

/// Public symbol IDs include aliases and are specific to the loaded grammar.
/// Resolve their names once, keeping all source and selection data per tree.
fn native_steps(tree: &Tree) -> Result<&'static [NativeStep]> {
    static TABLES: LazyLock<[(Language, Vec<NativeStep>); 2]> = LazyLock::new(|| {
        [tree_sitter_c::LANGUAGE, tree_sitter_cpp::LANGUAGE].map(|grammar| {
            let language = Language::new(grammar);
            let steps = (0..language.node_kind_count())
                .map(|id| match language.node_kind_for_id(id as u16) {
                    Some("comment" | "string_literal" | "raw_string_literal" | "char_literal") => {
                        NativeStep::SkipChildren
                    }
                    kind => kind
                        .and_then(NativeKind::of)
                        .map_or(NativeStep::Descend, NativeStep::Record),
                })
                .collect();
            (language, steps)
        })
    });
    let grammar = tree.language();
    TABLES
        .iter()
        .find(|(language, _)| language == &*grammar)
        .map(|(_, steps)| steps.as_slice())
        .context("Unknown native syntax grammar")
}

fn native_positions(tree: &Tree, deadline: Instant) -> Result<NativePositions> {
    let mut positions = NativePositions::default();
    let steps = native_steps(tree)?;
    let mut cursor = tree.walk();
    loop {
        ensure!(
            Instant::now() < deadline,
            "Native syntax traversal exceeded its budget"
        );
        ensure!(
            positions.visited < MAX_WORK,
            "Native syntax exceeds {MAX_WORK} nodes"
        );
        let step = *steps
            .get(usize::from(cursor.node().kind_id()))
            .context("Unknown native syntax symbol")?;
        positions.visited += 1;
        if let NativeStep::Record(group) = step {
            positions.indices[group as usize].push(cursor.descendant_index());
        }
        // Count the outer literal but skip its contents and documentation.
        if !matches!(step, NativeStep::SkipChildren) && cursor.goto_first_child() {
            continue;
        }
        loop {
            if cursor.goto_next_sibling() {
                break;
            }
            if !cursor.goto_parent() {
                return Ok(positions);
            }
        }
    }
}

pub(crate) fn parse(bytes: &[u8], language: &str, path: &str, deadline: Instant) -> Result<Tree> {
    let tree = parse_tree(bytes, language, path, deadline)?;
    if matches!(language, "c" | "cpp") && tree.root_node().has_error() {
        let problem = first_problem(&tree, deadline)?;
        let position = problem.start_position();
        let kind = if problem.is_missing() {
            "missing token"
        } else {
            "unexpected syntax"
        };
        anyhow::bail!(
            "Source syntax could not be parsed completely: {path}:{}:{} ({kind}, one-based byte column)",
            position.row + 1,
            position.column + 1
        );
    }
    ensure!(
        !tree.root_node().has_error(),
        "Source syntax could not be parsed completely: {path}"
    );
    Ok(tree)
}

/// Locate a failed parse without copying source text into execution errors.
/// Walk only the first erroneous subtree and charge sibling skips as well.
fn first_problem(tree: &Tree, deadline: Instant) -> Result<Node<'_>> {
    let mut problem = tree.root_node();
    let mut steps = 0;
    while !problem.is_error() && !problem.is_missing() {
        let mut next = None;
        for child in problem.children(&mut problem.walk()) {
            steps += 1;
            ensure!(
                steps <= MAX_WORK && Instant::now() < deadline,
                "Syntax error location exceeds work budget"
            );
            if child.has_error() || child.is_missing() || child.is_error() {
                next = Some(child);
                break;
            }
        }
        // The C grammar can recover a hidden token in a preprocessor
        // directive. Its narrowest visible owner still has a useful location.
        let Some(child) = next else { break };
        problem = child;
    }
    Ok(problem)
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

pub(super) fn check_size(bytes: &[u8], path: &str) -> Result<()> {
    ensure!(
        bytes.len() <= MAX_BYTES,
        "Review source exceeds 4 MiB: {path}"
    );
    Ok(())
}

fn parse_tree(bytes: &[u8], language: &str, path: &str, deadline: Instant) -> Result<Tree> {
    check_size(bytes, path)?;
    std::str::from_utf8(bytes).context("Review source is not UTF-8")?;
    ensure!(
        Instant::now() < deadline,
        "Syntax review exceeded its deadline"
    );
    parse_grammar(bytes, language, path, deadline)
}

/// Both review and entity extraction parse the same validated UTF-8 input.
pub(crate) fn parse_grammar(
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
    fn append_from(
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

    pub(crate) fn deadline(&self) -> Instant {
        self.deadline
    }

    pub(crate) fn charge_steps(&self, steps: usize) -> Result<()> {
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

/// A simple read cannot bind the name. Stop at any intervening expression
/// that might write, including an assignment inside a call argument or key.
fn simple_read(view: &View<'_>, mut node: Node<'_>) -> Result<bool> {
    while let Some(parent) = node.parent() {
        view.charge()?;
        match parent.kind() {
            "call" | "call_expression" => {
                return Ok(parent.child_by_field_name("function") == Some(node));
            }
            "new_expression" => return Ok(parent.child_by_field_name("constructor") == Some(node)),
            "arguments" | "argument_list" => return Ok(true),
            "variable_declarator" => return Ok(parent.child_by_field_name("value") == Some(node)),
            "assignment" | "assignment_expression" => {
                return Ok(parent.child_by_field_name("right") == Some(node));
            }
            "attribute"
            | "member_expression"
            | "subscript_expression"
            | "string"
            | "parenthesized_expression" => node = parent,
            _ => return Ok(false),
        }
    }
    Ok(false)
}

/// Every file-local definition of a name contains its exact source spelling.
/// Skip matches inside longer ASCII identifiers. Keep ambiguous Unicode
/// boundaries and comments, leaving the final decision to lexical scope.
fn include_definitions<'a>(
    view: &View<'a>,
    root: Node<'a>,
    mut source: &str,
    name: &str,
    selected: &BTreeMap<usize, Vec<Node<'a>>>,
    pending: &mut BTreeMap<usize, Node<'a>>,
) -> Result<()> {
    // Charge each search by input size as well as each statement visited.
    ensure!(!name.is_empty(), "Missing binding name");
    view.charge_steps(source.len().div_ceil(128))?;
    let mut offset = 0;
    while let Some(relative) = source.find(name) {
        view.charge()?;
        let occurrence = offset + relative;
        let end = occurrence + name.len();
        let word = |byte: &u8| byte.is_ascii_alphanumeric() || *byte == b'_';
        if view.bytes[..occurrence].last().is_some_and(word)
            || view.bytes.get(end).is_some_and(word)
        {
            source = &source[end - offset..];
            offset = end;
            continue;
        }
        let statement = root
            .first_child_for_byte(occurrence)
            .context("Missing source statement for name")?;
        let start = statement.start_byte();
        if !selected.contains_key(&start) && !pending.contains_key(&start) {
            // Check subsequent occurrences even in this statement. A call
            // argument or a later declaration can still bind the same name.
            if let Some(leaf) = statement.descendant_for_byte_range(occurrence, end)
                && simple_read(view, leaf)?
            {
                source = &source[end - offset..];
                offset = end;
                continue;
            }
            pending.insert(start, statement);
        }
        let end = statement.end_byte();
        ensure!(end > offset, "Source statement search did not advance");
        source = source
            .get(end - offset..)
            .context("Invalid source statement boundary")?;
        offset = end;
    }
    Ok(())
}

/// A full walk charges nearly two steps per node before lexical resolution.
/// Also use statement selection on medium modules with many independent
/// statements and few edits. Keep the ordinary walk for large single bodies.
pub(crate) fn sparse_edits(tree: &Tree, lines: &BTreeSet<usize>) -> bool {
    let root = tree.root_node();
    let nodes = root.descendant_count();
    lines.len() <= 64
        && (nodes > MAX_WORK / 2
            || (nodes >= MAX_WORK / 8 && root.named_child_count() >= 16 * lines.len().max(4)))
}

/// Retain assignment edges until their left side is needed. A definition
/// may be encountered before its use, during a search for another alias,
/// or after its name was already searched.
#[derive(Default)]
pub(crate) struct Dependencies<'a> {
    pub needed: BTreeSet<&'a str>,
    searched: BTreeSet<&'a str>,
    values: BTreeMap<&'a str, Vec<SourceValue<'a>>>,
}

struct SourceValue<'a> {
    expression: Node<'a>,
    member: Option<&'a str>,
}

impl<'a> Dependencies<'a> {
    pub fn bind(&mut self, name: &'a str, expression: Node<'a>, member: Option<&'a str>) {
        self.values
            .entry(name)
            .or_default()
            .push(SourceValue { expression, member });
        if self.searched.contains(name) {
            self.needed.insert(name);
        }
    }
}

type FollowUp = for<'a> fn(&View<'a>) -> Result<BTreeSet<&'a str>>;
type References = for<'a> fn(&View<'a>, Node<'a>, &mut BTreeSet<&'a str>) -> Result<()>;

/// A syntax adapter provides the node kinds and binding dependencies. A
/// missing stop condition means later declarations can affect any edit.
pub(crate) struct StatementSelection<'s> {
    pub kinds: &'s [&'s str],
    pub neighbors: bool,
    pub deferred: Option<fn(Node<'_>, &BTreeSet<usize>) -> bool>,
    pub references: References,
    /// After resolving the initial bindings, optionally follow one more
    /// group of roots. Both phases share the work budget and visited names.
    pub after_bindings: Option<FollowUp>,
}

/// Select complete top-level statements and follow bindings to a fixed
/// point. The callback flags potential changed calls while collecting names.
/// Only use this after a successful parse of the whole file.
pub(crate) fn linked_statements<'a>(
    tree: &'a Tree,
    bytes: &'a [u8],
    lines: &BTreeSet<usize>,
    deadline: Instant,
    selection: StatementSelection<'_>,
    dependencies: impl Fn(&View<'a>, Node<'a>, bool, &mut Dependencies<'a>) -> Result<bool>,
) -> Result<View<'a>> {
    let mut view = View::for_bindings(bytes, deadline);
    let mut pending = BTreeMap::new();
    for line in lines {
        view.charge()?;
        let row = line.checked_sub(1).context("Missing source row")?;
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
            if selection.neighbors {
                // A split constructor can cover two adjacent statements.
                for previous in [true, false] {
                    let mut neighbor = node;
                    while let Some(next) = if previous {
                        neighbor.prev_sibling()
                    } else {
                        neighbor.next_sibling()
                    } {
                        view.charge()?;
                        if !next.is_extra() {
                            pending.insert(next.start_byte(), next);
                            break;
                        }
                        neighbor = next;
                    }
                }
            }
            if !cursor.goto_next_sibling() {
                break;
            }
        }
    }

    let mut limit = if selection.deferred.is_some() {
        pending.last_key_value().map_or(0, |(_, n)| n.end_byte())
    } else {
        bytes.len()
    };
    let source = std::str::from_utf8(bytes)?;
    let mut selected = BTreeMap::new();
    let mut names = Dependencies::default();
    let mut edited = true;
    let mut after_bindings = selection.after_bindings;
    while !pending.is_empty() {
        let mut candidate = false;
        for (start, statement) in std::mem::take(&mut pending) {
            view.append_from(statement, lines, selection.kinds, |node, _| {
                // Check before filtering. A generator is a scope boundary
                // even though it is not itself a call or binding candidate.
                if edited
                    && limit < bytes.len()
                    && selection
                        .deferred
                        .is_some_and(|deferred| deferred(node, lines))
                {
                    limit = bytes.len();
                }
                false
            })?;
            for &node in &view.nodes {
                view.charge()?;
                candidate |= dependencies(&view, node, edited, &mut names)?;
            }
            selected.insert(start, std::mem::take(&mut view.nodes));
        }
        if edited && !candidate {
            // Binding changes alone cannot introduce a retained call.
            break;
        }
        edited = false;
        loop {
            while let Some(name) = names.needed.pop_first() {
                if names.searched.insert(name) {
                    include_definitions(
                        &view,
                        tree.root_node(),
                        &source[..limit],
                        name,
                        &selected,
                        &mut pending,
                    )?;
                }
                // Removing the edges also terminates cycles such as a = b,
                // b = a. All source and expression visits share this view.
                if let Some(values) = names.values.remove(name) {
                    for value in values {
                        view.charge()?;
                        names.needed.extend(value.member);
                        (selection.references)(&view, value.expression, &mut names.needed)?;
                    }
                }
            }
            if !pending.is_empty() {
                break;
            }
            let Some(follow) = after_bindings.take() else {
                break;
            };
            view.nodes.extend(selected.values().flatten().copied());
            names.needed = follow(&view)?;
            if names.needed.is_empty() {
                return Ok(view);
            }
            view.nodes.clear();
        }
    }
    view.nodes = selected.into_values().flatten().collect();
    Ok(view)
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
