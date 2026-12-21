//! Lexical GoogleTest pairs. Track named globals and static fixture fields,
//! keeping per-test locals and fresh fixture instances out of the shared set.
use super::{
    native_review::{Signal, Site, declarator, operator},
    syntax::review::View,
};
use anyhow::{Context, Result};
use std::{
    collections::{BTreeMap, BTreeSet},
    time::Instant,
};
use tree_sitter::{Node, Tree};

type Key<'a> = (&'a str, &'a str);

#[derive(PartialEq)]
enum Role {
    Test,
    SetUp,
    TearDown,
}

#[derive(Default)]
struct State<'a> {
    globals: BTreeMap<Key<'a>, Option<&'a str>>,
    setup: BTreeSet<(&'a str, Key<'a>)>,
    cleanup: BTreeSet<(&'a str, Key<'a>)>,
    dirty: BTreeMap<Key<'a>, Node<'a>>,
}

struct Case<'a> {
    suite: &'a str,
    body: Node<'a>,
    role: Role,
    locals: BTreeMap<&'a str, Vec<std::ops::Range<usize>>>,
    seen: BTreeSet<Key<'a>>,
    writes: BTreeMap<Key<'a>, Option<Node<'a>>>,
}

pub(crate) fn scan(
    tree: &Tree,
    bytes: &[u8],
    lines: &BTreeSet<usize>,
    deadline: Instant,
) -> Result<Vec<Site>> {
    let view = View::for_kinds(
        tree,
        bytes,
        lines,
        deadline,
        0,
        &[
            "declaration",
            "field_declaration",
            "function_definition",
            "identifier",
            "field_identifier",
        ],
    )?;
    let mut state = State::default();
    let mut current: Option<Case<'_>> = None;
    let mut sites = Vec::new();
    for &node in &view.nodes {
        view.charge()?;
        if current
            .as_ref()
            .is_some_and(|c| c.body.end_byte() <= node.start_byte())
            && let Some(case) = current.take()
        {
            case.finish(&mut state);
        }
        if let Some(case) = current.as_mut() {
            if node.start_byte() < case.body.start_byte() {
                continue;
            }
            if node.kind() == "declaration" {
                for item in node.children_by_field_name("declarator", &mut node.walk()) {
                    if let Some(local) = declarator(&view, item)? {
                        let owner = view
                            .ancestor(
                                node,
                                &[
                                    "compound_statement",
                                    "for_statement",
                                    "for_range_loop",
                                    "if_statement",
                                    "while_statement",
                                    "switch_statement",
                                ],
                            )?
                            .unwrap_or(case.body);
                        case.locals
                            .entry(view.text(local))
                            .or_default()
                            .push(local.start_byte()..owner.end_byte());
                    }
                }
            } else if matches!(node.kind(), "identifier" | "field_identifier") {
                case.use_name(&view, node, &state, &mut sites)?;
            }
        } else if node.kind() == "function_definition" {
            current = Case::start(&view, node)?;
        } else if matches!(node.kind(), "declaration" | "field_declaration") {
            state.declare(&view, node)?;
        }
    }
    Ok(sites)
}

fn fixture<'a>(view: &View<'a>, node: Node<'a>) -> Result<Option<&'a str>> {
    Ok(view
        .ancestor(node, &["class_specifier", "struct_specifier"])?
        .and_then(|class| class.child_by_field_name("name"))
        .map(|n| view.text(n)))
}

/// Match identifier nodes so words in comments, strings or longer names
/// cannot turn an independent initialization into a read-modify-write.
fn reads_state<'a>(view: &View<'a>, value: Node<'a>, key: &str) -> Result<bool> {
    let mut pending = vec![value];
    while let Some(node) = pending.pop() {
        view.charge()?;
        if matches!(node.kind(), "identifier" | "field_identifier") && view.text(node) == key {
            return Ok(true);
        }
        if !matches!(
            node.kind(),
            "string_literal" | "char_literal" | "raw_string_literal" | "comment"
        ) {
            pending.extend(view.children(node)?);
        }
    }
    Ok(false)
}

impl<'a> State<'a> {
    fn declare(&mut self, view: &View<'a>, node: Node<'a>) -> Result<()> {
        if view
            .ancestor(node, &["function_definition", "lambda_expression"])?
            .is_some()
        {
            return Ok(());
        }
        let mut shared = node.kind() == "declaration";
        for part in view.children(node)? {
            if part.kind() == "type_qualifier" && view.text(part) == "const" {
                return Ok(());
            }
            if part.kind() == "storage_class_specifier" && view.text(part) == "static" {
                shared = true
            }
        }
        if !shared {
            return Ok(());
        }
        let owner = fixture(view, node)?.unwrap_or("");
        for item in node.children_by_field_name("declarator", &mut node.walk()) {
            if let Some(name) = declarator(view, item)? {
                let initial = item
                    .child_by_field_name("value")
                    .or_else(|| node.child_by_field_name("default_value"))
                    .map(|v| view.text(v))
                    .or_else(|| {
                        // Uninitialized static scalars start at zero.
                        let ty = node.child_by_field_name("type")?;
                        match (item.kind(), view.text(ty)) {
                            ("pointer_declarator", _) => Some("nullptr"),
                            (_, "bool") => Some("false"),
                            (_, "int" | "unsigned" | "long" | "char" | "short") => Some("0"),
                            _ => None,
                        }
                    });
                self.globals.insert((owner, view.text(name)), initial);
            }
        }
        Ok(())
    }
}

impl<'a> Case<'a> {
    fn start(view: &View<'a>, node: Node<'a>) -> Result<Option<Self>> {
        let (Some(signature), Some(body)) = (
            node.child_by_field_name("declarator"),
            node.child_by_field_name("body"),
        ) else {
            return Ok(None);
        };
        let Some(name) = signature.child_by_field_name("declarator") else {
            return Ok(None);
        };
        let function = name.child_by_field_name("name").unwrap_or(name);
        let (suite, role) = match view.text(function) {
            "TEST" | "TEST_F" | "TEST_P" | "TYPED_TEST" | "TYPED_TEST_P" => {
                let Some(params) = signature.child_by_field_name("parameters") else {
                    return Ok(None);
                };
                let args = view.children(params)?;
                let [suite, _] = args.as_slice() else {
                    return Ok(None);
                };
                (view.text(*suite), Role::Test)
            }
            "SetUp" | "TearDown" => {
                let Some(suite) = name
                    .child_by_field_name("scope")
                    .map(|scope| view.text(scope))
                    .or(fixture(view, node)?)
                else {
                    return Ok(None);
                };
                (
                    suite,
                    if view.text(function) == "SetUp" {
                        Role::SetUp
                    } else {
                        Role::TearDown
                    },
                )
            }
            _ => return Ok(None),
        };
        Ok(Some(Self {
            suite,
            body,
            role,
            locals: BTreeMap::new(),
            seen: BTreeSet::new(),
            writes: BTreeMap::new(),
        }))
    }

    fn use_name(
        &mut self,
        view: &View<'a>,
        name: Node<'a>,
        state: &State<'a>,
        sites: &mut Vec<Site>,
    ) -> Result<()> {
        let key = view.text(name);
        if name.kind() == "identifier"
            && let Some(scopes) = self.locals.get_mut(key)
        {
            while scopes
                .last()
                .is_some_and(|scope| scope.end <= name.start_byte())
            {
                view.charge()?;
                scopes.pop();
            }
            if scopes
                .last()
                .is_some_and(|scope| scope.contains(&name.start_byte()))
            {
                return Ok(());
            }
        }
        let Some((symbol, initial)) = [(self.suite, key), ("", key)]
            .into_iter()
            .find_map(|k| state.globals.get(&k).map(|initial| (k, *initial)))
        else {
            return Ok(());
        };
        let mut part = name;
        let mut parent = name.parent().context("Missing test expression")?;
        if name.kind() == "field_identifier" {
            if !parent
                .child_by_field_name("argument")
                .is_some_and(|v| v.kind() == "this")
            {
                return Ok(());
            }
            part = parent;
            parent = part.parent().context("Missing test field owner")?;
        }
        let mut reset = false;
        let mut write = false;
        let mut clean = false;
        match parent.kind() {
            "assignment_expression" if parent.child_by_field_name("left") == Some(part) => {
                write = true;
                reset = operator(view, parent) == "=";
                if let Some(value) = parent.child_by_field_name("right") {
                    clean = reset && initial == Some(view.text(value));
                    // A self-dependent assignment reads the old value first.
                    if reset && reads_state(view, value, key)? {
                        reset = false;
                    }
                }
            }
            "update_expression" => write = true,
            "field_expression" if parent.child_by_field_name("argument") == Some(part) => {
                if let Some(field) = parent.child_by_field_name("field")
                    && parent.parent().is_some_and(|n| {
                        n.kind() == "call_expression"
                            && n.child_by_field_name("function") == Some(parent)
                    })
                {
                    match view.text(field) {
                        "clear" | "reset" => {
                            reset = true;
                            clean = true;
                            write = true;
                        }
                        "push_back" | "emplace_back" | "insert" | "erase" | "append" => {
                            write = true
                        }
                        _ => (),
                    }
                }
            }
            "call_expression" if parent.child_by_field_name("function") == Some(part) => {
                return Ok(());
            }
            _ => (),
        }
        // Conditional initialization may be bypassed. It cannot protect a
        // subsequent read or guarantee that the previous test was cleaned up.
        let guaranteed = reset && unconditional(view, parent, self.body)?;
        if self.role == Role::Test
            && (!reset || guaranteed)
            && self.seen.insert(symbol)
            && !reset
            && !state.setup.contains(&(self.suite, symbol))
            && let Some(&previous) = state.dirty.get(&symbol)
        {
            sites.extend(Site::pair(view, Signal::TestState, previous, name));
        }
        if self.role == Role::Test {
            if write && (!clean || guaranteed) {
                self.writes.insert(symbol, (!clean).then_some(name));
            }
        } else if guaranteed {
            self.writes.insert(symbol, None);
        } else if write && self.role == Role::TearDown && !clean {
            self.writes.remove(&symbol);
        }
        Ok(())
    }

    fn finish(self, state: &mut State<'a>) {
        for (key, last) in self.writes {
            let owner = (self.suite, key);
            match self.role {
                Role::SetUp => {
                    state.setup.insert(owner);
                }
                Role::TearDown => {
                    state.cleanup.insert(owner);
                }
                Role::Test => {
                    if let Some(name) = last
                        && !state.cleanup.contains(&owner)
                    {
                        state.dirty.insert(key, name);
                    } else {
                        state.dirty.remove(&key);
                    }
                }
            }
        }
    }
}

fn unconditional<'a>(view: &View<'a>, mut node: Node<'a>, body: Node<'a>) -> Result<bool> {
    while let Some(parent) = node.parent() {
        view.charge()?;
        if parent == body {
            return Ok(true);
        }
        if !matches!(
            parent.kind(),
            "compound_statement"
                | "expression_statement"
                | "call_expression"
                | "parenthesized_expression"
        ) {
            return Ok(false);
        }
        node = parent;
    }
    Ok(false)
}
