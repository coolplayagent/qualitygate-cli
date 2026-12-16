//! Resolve test kinds through local declarations and top-level annotation
//! types in the selected Java snapshot. Derived kinds never fabricate markers.
use super::{Node, text};
use anyhow::{Result, ensure};
use std::{
    cell::Cell,
    collections::{BTreeMap, BTreeSet},
    sync::{Arc, LazyLock},
    time::{Duration, Instant},
};

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, serde::Serialize)]
pub(crate) enum Kind {
    Ordinary,
    Factory,
    Template,
    Parameterized,
}

fn framework(name: &str) -> Option<Kind> {
    // Preserve short-name discovery in snippets without explicit imports.
    match name {
        "Test"
        | "org.junit.Test"
        | "org.testng.annotations.Test"
        | "org.junit.jupiter.api.Test" => Some(Kind::Ordinary),
        "TestFactory" | "org.junit.jupiter.api.TestFactory" => Some(Kind::Factory),
        "RepeatedTest"
        | "TestTemplate"
        | "org.junit.jupiter.api.RepeatedTest"
        | "org.junit.jupiter.api.TestTemplate" => Some(Kind::Template),
        "ParameterizedTest" | "org.junit.jupiter.params.ParameterizedTest" => {
            Some(Kind::Parameterized)
        }
        _ => None,
    }
}

#[derive(Clone, Copy, Default, PartialEq, Eq, PartialOrd, Ord, serde::Serialize)]
enum Evidence {
    #[default]
    Other,
    Test(Kind),
    Ambiguous,
}

enum Target {
    Direct(Evidence),
    Declaration(usize),
}

struct Budget {
    deadline: Instant,
    steps: Cell<usize>,
}

impl Budget {
    fn new(deadline: Instant) -> Self {
        Self {
            deadline,
            steps: Cell::new(0),
        }
    }
    fn step(&self) -> Result<()> {
        self.steps.set(self.steps.get() + 1);
        ensure!(
            self.steps.get() <= 200_000 && Instant::now() < self.deadline,
            "Java annotation discovery exceeded its budget"
        );
        Ok(())
    }
}

#[derive(Default)]
struct Graph {
    kinds: BTreeMap<usize, Evidence>,
    dependents: BTreeMap<usize, Vec<usize>>,
    pending: Vec<(usize, Evidence)>,
}

impl Graph {
    fn link(&mut self, id: usize, target: Target) {
        match target {
            Target::Direct(Evidence::Other) => {}
            Target::Direct(kind) => self.pending.push((id, kind)),
            Target::Declaration(parent) => self.dependents.entry(parent).or_default().push(id),
        }
    }
    /// Each edge propagates only a stronger classification. Annotation cycles
    /// with no framework seed therefore terminate without creating tests.
    fn resolve(mut self, budget: &Budget) -> Result<BTreeMap<usize, Evidence>> {
        while let Some((id, kind)) = self.pending.pop() {
            budget.step()?;
            if self
                .kinds
                .get(&id)
                .is_some_and(|previous| *previous >= kind)
            {
                continue;
            }
            self.kinds.insert(id, kind);
            if let Some(children) = self.dependents.get(&id) {
                self.pending
                    .extend(children.iter().map(|child| (*child, kind)));
            }
        }
        Ok(self.kinds)
    }
}

#[derive(Default)]
struct Names {
    package: String,
    explicit: BTreeMap<String, Option<String>>,
    wildcards: BTreeSet<String>,
}
impl Names {
    fn new(root: Node<'_>, imports: &[Node<'_>], bytes: &[u8], budget: &Budget) -> Result<Self> {
        let mut names = Self::default();
        if let Some(decl) = root
            .named_children(&mut root.walk())
            .find(|n| !n.is_extra())
            && decl.kind() == "package_declaration"
            && let Some(path) = decl
                .named_children(&mut decl.walk())
                .find(|n| matches!(n.kind(), "identifier" | "scoped_identifier"))
        {
            names.package = qualified(path, bytes);
        }
        for import in imports {
            budget.step()?;
            let mut cursor = import.walk();
            let mut parts = import.named_children(&mut cursor).filter(|n| !n.is_extra());
            if let Some(path) = parts.next() {
                let full = qualified(path, bytes);
                if parts.next().is_some_and(|part| part.kind() == "asterisk") {
                    names.wildcards.insert(full);
                } else if let Some(name) = path.child_by_field_name("name") {
                    let key = text(name, bytes);
                    names
                        .explicit
                        .entry(key.into())
                        .and_modify(|existing| {
                            if existing.as_ref() != Some(&full) {
                                *existing = None;
                            }
                        })
                        .or_insert(Some(full));
                }
            }
        }
        Ok(names)
    }

    fn resolve(
        &self,
        name: &str,
        budget: &Budget,
        lookup: impl Fn(&str) -> Option<Target>,
    ) -> Result<Target> {
        budget.step()?;
        let qualified = |path: &str| {
            lookup(path).or_else(|| framework(path).map(|k| Target::Direct(Evidence::Test(k))))
        };
        if name.contains('.') {
            // Legacy snippets used this fully qualified spelling. Do not
            // invent it for api.* imports alongside the real params.* type.
            let legacy = if name == "org.junit.jupiter.api.ParameterizedTest" {
                Evidence::Test(Kind::Parameterized)
            } else {
                Evidence::Other
            };
            return Ok(qualified(name).unwrap_or(Target::Direct(legacy)));
        }
        if let Some(path) = self.explicit.get(name) {
            let Some(path) = path else {
                return Ok(Target::Direct(Evidence::Ambiguous));
            };
            // A foreign explicit import also suppresses the conventional
            // framework short name when its definition is external.
            return Ok(qualified(path).unwrap_or(Target::Direct(Evidence::Other)));
        }
        if let Some(target) = lookup(&self.key(name)?) {
            return Ok(target);
        }
        let mut candidate = None;
        for prefix in &self.wildcards {
            budget.step()?;
            if let Some(target) = qualified(&join(prefix, name)?) {
                if candidate.is_some() {
                    return Ok(Target::Direct(Evidence::Ambiguous));
                }
                candidate = Some(target);
            }
        }
        Ok(candidate.unwrap_or_else(|| {
            Target::Direct(framework(name).map_or(Evidence::Other, Evidence::Test))
        }))
    }

    fn key(&self, name: &str) -> Result<String> {
        join(&self.package, name)
    }
}

fn join(package: &str, name: &str) -> Result<String> {
    ensure!(
        package.len() + name.len() <= 4096,
        "Java annotation name exceeds 4096 bytes"
    );
    if package.is_empty() {
        Ok(name.to_owned())
    } else {
        Ok(format!("{package}.{name}"))
    }
}

#[derive(Default)]
pub(super) struct Index {
    pub(super) digest: String,
    entries: BTreeMap<String, Evidence>,
}

struct Declaration {
    scope: Arc<Names>,
    parents: Vec<String>,
}

impl Index {
    /// The byte prefilter admits possible declarations only. Classification,
    /// nesting and names always come from the strict parser.
    pub(super) fn collect(
        files: &BTreeMap<String, crate::snapshot::File>,
        cache: Option<&super::Cache>,
        deadline: Instant,
    ) -> Result<Self> {
        static DECLARATION: LazyLock<regex::bytes::Regex> = LazyLock::new(|| {
            regex::bytes::Regex::new(r"(?s)@(?:\s|/\*.*?\*/|//[^\n]*\n)*interface\b")
                .expect("fixed Java declaration filter")
        });
        let budget = Budget::new(deadline);
        let mut declarations = BTreeMap::<String, Option<Declaration>>::new();
        let mut bytes_seen = 0usize;
        let mut key_bytes = 0usize;
        for (path, file) in files {
            if !path.ends_with(".java") {
                continue;
            }
            budget.step()?;
            let bytes = &file.bytes;
            if !bytes.contains(&b'@') || !DECLARATION.is_match(bytes) {
                continue;
            }
            bytes_seen = bytes_seen.saturating_add(bytes.len());
            ensure!(
                bytes_seen <= 32 * 1024 * 1024,
                "Java annotation inputs exceed 32 MiB"
            );
            let end = deadline.min(Instant::now() + Duration::from_secs(2));
            let parsed = super::review_tree(cache, path, "java", bytes, end, || {
                super::review::parse(bytes, "java", path, end)
            })?;
            let root = parsed.tree.root_node();
            ensure!(
                root.descendant_count() <= 200_000,
                "Java annotation source exceeds node budget: {path}"
            );
            let mut imports = Vec::new();
            let mut types = Vec::new();
            for node in root.named_children(&mut root.walk()) {
                budget.step()?;
                match node.kind() {
                    "annotation_type_declaration" => types.push(node),
                    "import_declaration" => imports.push(node),
                    _ => {}
                }
            }
            let scope = Arc::new(Names::new(root, &imports, bytes, &budget)?);
            for node in types {
                let name = node
                    .child_by_field_name("name")
                    .ok_or_else(|| anyhow::anyhow!("Missing Java annotation name: {path}"))?;
                let key = scope.key(text(name, bytes))?;
                key_bytes = key_bytes.saturating_add(key.len());
                ensure!(
                    key_bytes <= 8 * 1024 * 1024,
                    "Java annotation names exceed 8 MiB"
                );
                let mut parents = Vec::new();
                for (name, _) in annotations(node, bytes) {
                    budget.step()?;
                    parents.push(name);
                }
                declarations
                    .entry(key)
                    .and_modify(|previous| *previous = None)
                    .or_insert_with(|| {
                        Some(Declaration {
                            scope: Arc::clone(&scope),
                            parents,
                        })
                    });
                ensure!(
                    declarations.len() <= 50_000,
                    "Java annotation index exceeds 50000 declarations"
                );
            }
        }
        let ids: BTreeMap<_, _> = declarations
            .keys()
            .enumerate()
            .map(|(i, name)| (name.as_str(), i))
            .collect();
        let mut graph = Graph::default();
        for (id, declaration) in declarations.values().enumerate() {
            budget.step()?;
            let Some(decl) = declaration else {
                graph.link(id, Target::Direct(Evidence::Ambiguous));
                continue;
            };
            for parent in &decl.parents {
                graph.link(
                    id,
                    decl.scope.resolve(parent, &budget, |key| {
                        ids.get(key).copied().map(Target::Declaration)
                    })?,
                );
            }
        }
        let kinds = graph.resolve(&budget)?;
        let entries: BTreeMap<_, _> = declarations
            .into_keys()
            .enumerate()
            .map(|(id, key)| (key, kinds.get(&id).copied().unwrap_or_default()))
            .collect();
        let digest = if entries.is_empty() {
            String::new()
        } else {
            crate::snapshot::digest(&serde_json::to_vec(&entries)?)
        };
        budget.step()?;
        Ok(Self { digest, entries })
    }
}

pub(super) struct Java<'a> {
    names: Names,
    local: BTreeMap<(usize, &'a str), usize>,
    kinds: BTreeMap<usize, Evidence>,
    external: Option<&'a Index>,
    budget: Budget,
}

impl<'a> Java<'a> {
    pub(super) fn new(
        root: Node<'_>,
        imports: &[Node<'_>],
        declarations: &[Node<'_>],
        bytes: &'a [u8],
        deadline: Instant,
        external: Option<&'a Index>,
    ) -> Result<Self> {
        let budget = Budget::new(deadline);
        let mut index = Self {
            names: Names::new(root, imports, bytes, &budget)?,
            local: BTreeMap::new(),
            kinds: BTreeMap::new(),
            external,
            budget,
        };
        // A nested annotation can shadow an import in only one class.
        for &decl in declarations {
            if let (Some(scope), Some(name)) = (decl.parent(), decl.child_by_field_name("name")) {
                index
                    .local
                    .insert((scope.id(), text(name, bytes)), decl.id());
            }
        }
        let mut graph = Graph::default();
        for &decl in declarations {
            index.budget.step()?;
            for (name, _) in annotations(decl, bytes) {
                graph.link(decl.id(), index.resolve(decl, &name)?);
            }
        }
        index.kinds = graph.resolve(&index.budget)?;
        Ok(index)
    }

    fn resolve(&self, node: Node<'_>, name: &str) -> Result<Target> {
        if !name.contains('.') && !self.local.is_empty() {
            let mut scope = node.parent();
            while let Some(parent) = scope {
                self.budget.step()?;
                if let Some(id) = self.local.get(&(parent.id(), name)) {
                    return Ok(Target::Declaration(*id));
                }
                scope = parent.parent();
            }
        }
        self.names.resolve(name, &self.budget, |key| {
            self.external?.entries.get(key).copied().map(Target::Direct)
        })
    }

    pub(super) fn package(&self) -> &str {
        &self.names.package
    }

    pub(super) fn classify(
        &self,
        method: Node<'_>,
        bytes: &[u8],
        declared: &mut BTreeMap<String, String>,
    ) -> Result<Option<Kind>> {
        let mut kind = None;
        for (name, raw) in annotations(method, bytes) {
            let evidence = match self.resolve(method, &name)? {
                Target::Direct(evidence) => evidence,
                Target::Declaration(id) => self.kinds.get(&id).copied().unwrap_or_default(),
            };
            match evidence {
                Evidence::Test(found) => kind = kind.max(Some(found)),
                Evidence::Ambiguous => anyhow::bail!("Ambiguous Java test annotation: {name}"),
                Evidence::Other => {}
            }
            declared.insert(name.rsplit('.').next().unwrap_or(&name).into(), raw.into());
        }
        Ok(kind)
    }
}

fn qualified(mut node: Node<'_>, bytes: &[u8]) -> String {
    let mut parts = Vec::new();
    while let (Some(scope), Some(name)) = (
        node.child_by_field_name("scope"),
        node.child_by_field_name("name"),
    ) {
        parts.push(text(name, bytes));
        node = scope;
    }
    parts.push(text(node, bytes));
    parts.reverse();
    parts.join(".")
}

fn annotations<'a>(node: Node<'_>, bytes: &'a [u8]) -> Vec<(String, &'a str)> {
    let mut cursor = node.walk();
    let Some(modifiers) = node
        .named_children(&mut cursor)
        .find(|n| n.kind() == "modifiers")
    else {
        return Vec::new();
    };
    let mut cursor = modifiers.walk();
    modifiers
        .named_children(&mut cursor)
        .filter(|n| matches!(n.kind(), "annotation" | "marker_annotation"))
        .filter_map(|n| {
            Some((
                qualified(n.child_by_field_name("name")?, bytes),
                text(n, bytes),
            ))
        })
        .collect()
}

/// Java permits whitespace and comments between the two tokens of
/// `@interface`, which the grammar lexes as one. Only retry a recognized
/// marker on the same line. Moving the sigil into adjacent whitespace in a
/// private copy keeps every original comment and identifier at its offset.
pub(super) fn recover_split_keyword(
    original: tree_sitter::Tree,
    bytes: &[u8],
    deadline: Instant,
    mut parse: impl FnMut(&[u8]) -> Result<tree_sitter::Tree>,
) -> Result<tree_sitter::Tree> {
    let root = original.root_node();
    ensure!(
        root.descendant_count() <= super::review::MAX_WORK,
        "Java recovery exceeds node budget"
    );
    let budget = Budget::new(deadline);
    let mut pending = vec![root];
    let mut positions = Vec::new();
    while let Some(node) = pending.pop() {
        budget.step()?;
        if node.kind() == "marker_annotation"
            && !node.has_error()
            && let Some(name) = node.child_by_field_name("name")
            && text(name, bytes) == "interface"
            && name.start_position().row == node.start_position().row
            && name.start_byte() > node.start_byte() + 1
            && bytes[node.start_byte()] == b'@'
            && matches!(bytes[name.start_byte() - 1], b' ' | b'\t')
        {
            positions.push((node.start_byte(), name.start_byte() - 1));
        }
        pending.extend(node.named_children(&mut node.walk()));
    }
    if positions.is_empty() {
        return Ok(original);
    }
    ensure!(
        bytes.len() <= super::review::MAX_BYTES,
        "Java recovery exceeds byte budget"
    );
    let mut input = bytes.to_vec();
    for &(start, end) in &positions {
        input.swap(start, end);
    }
    let recovered = parse(&input)?;
    let root = recovered.root_node();
    for (_, end) in positions {
        budget.step()?;
        if !root
            .descendant_for_byte_range(end, end + 10)
            .is_some_and(|token| {
                token.kind() == "@interface"
                    && token
                        .parent()
                        .is_some_and(|parent| parent.kind() == "annotation_type_declaration")
            })
        {
            return Ok(original);
        }
    }
    Ok(recovered)
}
