//! Bounded, invocation-owned syntax facts; paths and exact content bind every hit.
use super::{
    Structure,
    java_annotations::Index,
    parse_before, parse_in,
    python_calls::Call,
    review::{self, ChangedCall, NativeFacts, Parsed},
};
use crate::source_analysis::native_sites::Site;
use crate::source_analysis::rust_functions::Functions;
use anyhow::{Result, ensure};
use std::{
    collections::{BTreeMap, BTreeSet},
    mem::size_of,
    sync::{Arc, Mutex, OnceLock},
    time::Instant,
};
use tree_sitter::Tree;

const MAX_ENTRIES: usize = 4096;
const MAX_BYTES: usize = 32 * 1024 * 1024;

#[derive(Default)]
pub struct Cache {
    state: Mutex<State>,
}

type InputCache<T> = BTreeMap<(String, String), (Arc<T>, usize)>;
type TreeKey = (String, String, &'static str);

#[derive(Default)]
struct State {
    entries: InputCache<Structure>,
    trees: BTreeMap<TreeKey, (Parsed, usize)>,
    symbols: BTreeMap<TreeKey, (Vec<&'static str>, usize)>,
    python: InputCache<[Call]>,
    changed: InputCache<[ChangedCall]>,
    native: InputCache<NativeFacts>,
    contextual: InputCache<[Site]>,
    rust_functions: InputCache<Functions>,
    bytes: usize,
}

impl Cache {
    /// A cache hit never bypasses the caller's deadline. Errors are never cached.
    pub fn parse_before(
        &self,
        path: &str,
        bytes: &[u8],
        deadline: Instant,
    ) -> Result<Option<Arc<Structure>>> {
        self.parse_in(path, bytes, deadline, None)
    }

    fn parse_in(
        &self,
        path: &str,
        bytes: &[u8],
        deadline: Instant,
        java: Option<&Index>,
    ) -> Result<Option<Arc<Structure>>> {
        check_deadline(path, deadline)?;
        let mut digest = crate::snapshot::digest(bytes);
        if let Some(index) = java {
            // The same Java method bytes may be a test on only one side
            // of the diff. Include the effective annotation map on every hit.
            digest.push_str(&index.digest);
        }
        let key = (path.to_owned(), digest);
        check_deadline(path, deadline)?;
        if let Some((view, _)) = self
            .state
            .lock()
            .map_err(|_| anyhow::anyhow!("Syntax cache state unavailable"))?
            .entries
            .get(&key)
        {
            let view = Arc::clone(view);
            check_deadline(path, deadline)?;
            return Ok(Some(view));
        }
        let Some(view) = parse_in(path, bytes, deadline, java)? else {
            return Ok(None);
        };
        let view = Arc::new(view);
        let charge = retained_bytes(&view)
            .saturating_add(key.0.capacity())
            .saturating_add(key.1.capacity())
            .saturating_add(256);
        check_deadline(path, deadline)?;
        let mut state = self
            .state
            .lock()
            .map_err(|_| anyhow::anyhow!("Syntax cache state unavailable"))?;
        retain(&mut state, key, &view, charge, MAX_ENTRIES, MAX_BYTES);
        check_deadline(path, deadline)?;
        Ok(Some(view))
    }
}

/// Only complete resolutions over the same KINDS and identical work budget
/// are reusable. Lookup and eviction never hold the lock during analysis.
pub(crate) fn python_calls(
    cache: Option<&Cache>,
    path: &str,
    bytes: &[u8],
    deadline: Instant,
    collect: impl FnOnce() -> Result<Vec<Call>>,
) -> Result<Arc<[Call]>> {
    derived_facts(
        cache,
        path,
        bytes,
        deadline,
        None,
        |s| &mut s.python,
        || collect().map(Arc::from),
    )
}

/// A modified Python file can have a partial binding index. Cache only
/// completed observations under the exact grammar, source and diff. Never
/// let a partial resolution satisfy an added-file or different-line check.
pub(crate) fn changed_calls(
    cache: Option<&Cache>,
    path: &str,
    language: &'static str,
    bytes: &[u8],
    lines: &BTreeSet<usize>,
    deadline: Instant,
    collect: impl FnOnce() -> Result<Vec<ChangedCall>>,
) -> Result<Arc<[ChangedCall]>> {
    derived_facts(
        cache,
        path,
        bytes,
        deadline,
        Some((language, lines)),
        |s| &mut s.changed,
        || collect().map(Arc::from),
    )
}

/// Changed native sites remain reusable after the much larger tree is
/// evicted. Even an empty set requires complete syntax for this exact input.
pub(crate) fn native_facts(
    cache: Option<&Cache>,
    path: &str,
    language: &'static str,
    bytes: &[u8],
    lines: &BTreeSet<usize>,
    deadline: Instant,
    collect: impl FnOnce() -> Result<NativeFacts>,
) -> Result<Arc<NativeFacts>> {
    derived_facts(
        cache,
        path,
        bytes,
        deadline,
        Some((language, lines)),
        |s| &mut s.native,
        || collect().map(Arc::new),
    )
}

/// Only positions from a complete local analysis are shared. The configured
/// protocol fields and the baseline-dependent layout comparison stay outside.
pub(crate) fn context_sites(
    cache: Option<&Cache>,
    path: &str,
    language: &'static str,
    bytes: &[u8],
    lines: &BTreeSet<usize>,
    deadline: Instant,
    collect: impl FnOnce() -> Result<Vec<Site>>,
) -> Result<Arc<[Site]>> {
    derived_facts(
        cache,
        path,
        bytes,
        deadline,
        Some((language, lines)),
        |s| &mut s.contextual,
        || collect().map(Arc::from),
    )
}

/// Rust tool inventories have their own aggregate byte limit. Large single
/// files are parsed under that limit but bypass the review cache.
pub(crate) fn rust_functions(
    cache: Option<&Cache>,
    path: &str,
    bytes: &[u8],
    deadline: Instant,
    collect: impl FnOnce() -> Result<Functions>,
) -> Result<Arc<Functions>> {
    if bytes.len() > review::MAX_BYTES {
        check_deadline(path, deadline)?;
        let functions = collect()?;
        check_deadline(path, deadline)?;
        return Ok(Arc::new(functions));
    }
    derived_facts(
        cache,
        path,
        bytes,
        deadline,
        None,
        |state| &mut state.rust_functions,
        || collect().map(Arc::new),
    )
}

trait Retained {
    fn bytes(&self) -> usize;
}

impl<T> Retained for [T] {
    fn bytes(&self) -> usize {
        std::mem::size_of_val(self)
    }
}

impl Retained for Functions {
    fn bytes(&self) -> usize {
        self.retained_bytes()
    }
}

impl Retained for NativeFacts {
    fn bytes(&self) -> usize {
        self.retained_bytes()
    }
}

fn derived_facts<T: Retained + ?Sized>(
    cache: Option<&Cache>,
    path: &str,
    bytes: &[u8],
    deadline: Instant,
    selection: Option<(&str, &BTreeSet<usize>)>,
    table: fn(&mut State) -> &mut InputCache<T>,
    collect: impl FnOnce() -> Result<Arc<T>>,
) -> Result<Arc<T>> {
    check_deadline(path, deadline)?;
    review::check_size(bytes, path)?;
    // Bound temporary key material even for a file made of empty lines.
    let Some(cache) = cache.filter(|_| selection.is_none_or(|(_, lines)| lines.len() <= 65_536))
    else {
        let sites = collect()?;
        check_deadline(path, deadline)?;
        return Ok(sites);
    };
    let mut digest = crate::snapshot::digest(bytes);
    if let Some((language, lines)) = selection {
        let rows: Vec<_> = lines.iter().flat_map(|n| n.to_le_bytes()).collect();
        digest.push_str(language);
        digest.push_str(&crate::snapshot::digest(&rows));
    }
    let key = (path.to_owned(), digest);
    check_deadline(path, deadline)?;
    let lock = || {
        cache
            .state
            .lock()
            .map_err(|_| anyhow::anyhow!("Syntax cache state unavailable"))
    };
    if let Some((sites, _)) = table(&mut *lock()?).get(&key) {
        check_deadline(path, deadline)?;
        return Ok(Arc::clone(sites));
    }
    let sites = collect()?;
    check_deadline(path, deadline)?;
    let charge = sites
        .bytes()
        .saturating_add(key.0.capacity())
        .saturating_add(key.1.capacity())
        .saturating_add(256);
    let mut state = lock()?;
    if !table(&mut state).contains_key(&key) && reserve(&mut state, charge, MAX_ENTRIES, MAX_BYTES)
    {
        table(&mut state).insert(key, (Arc::clone(&sites), charge));
    }
    check_deadline(path, deadline)?;
    Ok(sites)
}

/// A complete grammar inventory can outlive its tree. Absence applies to
/// every line selection. A possible match always needs the original analysis.
pub(crate) struct NodeScan<'a> {
    collect: Option<(&'a Cache, TreeKey)>,
}

impl<'a> NodeScan<'a> {
    pub(crate) fn prepare(
        cache: Option<&'a Cache>,
        path: &str,
        language: &'static str,
        bytes: &[u8],
        deadline: Instant,
        kinds: &[&str],
    ) -> Result<Option<Self>> {
        let scan = Self { collect: None };
        let Some(cache) =
            cache.filter(|_| matches!(language, "go" | "python" | "java") && !kinds.is_empty())
        else {
            return Ok(Some(scan));
        };
        review::check_size(bytes, path)?;
        check_deadline(path, deadline)?;
        let key = (path.to_owned(), crate::snapshot::digest(bytes), language);
        let state = cache
            .state
            .lock()
            .map_err(|_| anyhow::anyhow!("Syntax cache state unavailable"))?;
        check_deadline(path, deadline)?;
        if let Some((symbols, _)) = state.symbols.get(&key) {
            return Ok(kinds
                .iter()
                .any(|kind| symbols.contains(kind))
                .then_some(scan));
        }
        Ok(Some(Self {
            collect: Some((cache, key)),
        }))
    }

    pub(crate) fn view<'t>(
        self,
        tree: &'t Tree,
        bytes: &'t [u8],
        lines: &BTreeSet<usize>,
        deadline: Instant,
        work: usize,
        kinds: &[&str],
    ) -> Result<review::View<'t>> {
        let Some((cache, key)) = self.collect.filter(|_| {
            // A later selection charges up to two steps for each visited
            // symbol. Never use absence to satisfy an over-budget input.
            work == 0
                && !tree.root_node().has_error()
                && tree.root_node().descendant_count() <= review::MAX_WORK / 2
        }) else {
            return review::View::for_kinds(tree, bytes, lines, deadline, work, kinds);
        };
        // Public symbols use 16-bit IDs. Unknown grammar IDs must not index
        // outside a language table or establish a negative lookup.
        let mut seen = vec![false; tree.language().node_kind_count()];
        let mut complete = true;
        let mut symbols = Vec::new();
        let view =
            review::View::scan_until(tree, bytes, lines, deadline, work, kinds, |node, _| {
                let Some(known) = seen.get_mut(usize::from(node.kind_id())) else {
                    complete = false;
                    return false;
                };
                if !std::mem::replace(known, true) {
                    symbols.push(node.kind());
                }
                false
            })?;
        check_deadline(&key.0, deadline)?;
        if !complete {
            return Ok(view);
        }
        let charge =
            key.0.capacity() + key.1.capacity() + 512 + symbols.capacity() * size_of::<&str>();
        let mut state = cache
            .state
            .lock()
            .map_err(|_| anyhow::anyhow!("Syntax cache state unavailable"))?;
        if !state.symbols.contains_key(&key) && reserve(&mut state, charge, MAX_ENTRIES, MAX_BYTES)
        {
            state.symbols.insert(key, (symbols, charge));
        }
        Ok(view)
    }
}

/// Only immutable syntax is shared. Each evaluator checks its own selection,
/// deadline and diagnostic budgets.
pub(crate) fn review_tree(
    cache: Option<&Cache>,
    path: &str,
    language: &'static str,
    bytes: &[u8],
    deadline: Instant,
    parse: impl FnOnce() -> Result<Tree>,
) -> Result<Parsed> {
    review::check_size(bytes, path)?;
    let Some(cache) = cache else {
        return Parsed::new(parse()?, language, deadline);
    };
    check_deadline(path, deadline)?;
    let key = (path.to_owned(), crate::snapshot::digest(bytes), language);
    let lock = || {
        cache
            .state
            .lock()
            .map_err(|_| anyhow::anyhow!("Syntax cache state unavailable"))
    };
    if let Some((tree, _)) = lock()?.trees.get(&key) {
        let tree = tree.clone();
        check_deadline(path, deadline)?;
        return Ok(tree);
    }
    check_deadline(path, deadline)?;
    let parsed = Parsed::new(parse()?, language, deadline)?;
    check_deadline(path, deadline)?;
    // A recovered Shell tree is evidence only for the comparison rule.
    if !parsed.tree.root_node().has_error() {
        // Tree-sitter does not expose allocator usage. Charge both native node
        // count and source length, sharing the existing fact-retention limits.
        let charge = parsed
            .tree
            .root_node()
            .descendant_count()
            .saturating_mul(256)
            .saturating_add(parsed.index_bytes())
            .saturating_add(bytes.len().saturating_mul(4))
            .saturating_add(key.0.capacity())
            .saturating_add(key.1.capacity())
            .saturating_add(512);
        let mut state = lock()?;
        if !state.trees.contains_key(&key) && reserve(&mut state, charge, MAX_ENTRIES, MAX_BYTES) {
            state.trees.insert(key, (parsed.clone(), charge));
        }
    }
    check_deadline(path, deadline)?;
    Ok(parsed)
}

fn check_deadline(path: &str, deadline: Instant) -> Result<()> {
    ensure!(
        Instant::now() < deadline,
        "Syntax parsing exceeded its budget: {path}"
    );
    Ok(())
}

fn retain(
    state: &mut State,
    key: (String, String),
    view: &Arc<Structure>,
    charge: usize,
    max_entries: usize,
    max_bytes: usize,
) {
    if !state.entries.contains_key(&key) && reserve(state, charge, max_entries, max_bytes) {
        state.entries.insert(key, (Arc::clone(view), charge));
    }
}

fn reserve(state: &mut State, charge: usize, max_entries: usize, max_bytes: usize) -> bool {
    if charge > max_bytes || max_entries == 0 {
        return false;
    }
    // Eviction changes reuse only. A source too large to retain is still parsed
    // with the same syntax and deadline limits, never reported clean by default.
    while state.entries.len()
        + state.trees.len()
        + state.symbols.len()
        + state.python.len()
        + state.changed.len()
        + state.native.len()
        + state.contextual.len()
        + state.rust_functions.len()
        >= max_entries
        || state.bytes.saturating_add(charge) > max_bytes
    {
        let removed = state
            .trees
            .pop_first()
            .map(|(_, (_, size))| size)
            .or_else(|| state.symbols.pop_first().map(|(_, (_, size))| size))
            .or_else(|| state.entries.pop_first().map(|(_, (_, size))| size))
            .or_else(|| state.python.pop_first().map(|(_, (_, size))| size))
            .or_else(|| state.changed.pop_first().map(|(_, (_, size))| size))
            .or_else(|| state.native.pop_first().map(|(_, (_, size))| size))
            .or_else(|| state.contextual.pop_first().map(|(_, (_, size))| size))
            .or_else(|| state.rust_functions.pop_first().map(|(_, (_, size))| size));
        let Some(removed) = removed else {
            return false;
        };
        state.bytes -= removed;
    }
    state.bytes += charge;
    true
}

fn retained_bytes(view: &Structure) -> usize {
    let mut bytes = size_of::<Structure>() + view.language.capacity();
    bytes = bytes.saturating_add(
        view.java_methods
            .capacity()
            .saturating_mul(size_of::<(usize, super::java_annotations::Kind)>())
            .saturating_add(view.java_package.capacity()),
    );
    bytes = bytes.saturating_add(
        view.nonblank_lines
            .capacity()
            .saturating_mul(size_of::<usize>()),
    );
    bytes = bytes.saturating_add(
        view.tests
            .capacity()
            .saturating_mul(size_of::<super::Entity>()),
    );
    bytes = bytes.saturating_add(
        view.comments
            .capacity()
            .saturating_mul(size_of::<super::Comment>()),
    );
    bytes = bytes.saturating_add(
        view.imports
            .capacity()
            .saturating_mul(size_of::<super::Import>()),
    );
    bytes = bytes.saturating_add(
        view.rust_use_arguments
            .capacity()
            .saturating_mul(size_of::<std::ops::Range<usize>>()),
    );
    for test in &view.tests {
        for text in [
            &test.name,
            &test.symbol,
            &test.body_digest,
            &test.shape_digest,
        ] {
            bytes = bytes.saturating_add(text.capacity());
        }
        for (name, value) in &test.annotations {
            bytes = bytes
                .saturating_add(256)
                .saturating_add(name.capacity())
                .saturating_add(value.capacity());
        }
    }
    for text in view
        .comments
        .iter()
        .map(|item| &item.text)
        .chain(view.imports.iter().map(|item| &item.text))
    {
        bytes = bytes.saturating_add(text.capacity());
    }
    bytes
}

/// One side of one immutable comparison. Parallel files share the index,
/// while import/comment-only rules and non-Java input avoid the scan.
pub(crate) struct TestSources<'a> {
    files: &'a BTreeMap<String, crate::snapshot::File>,
    index: OnceLock<Result<Index, String>>,
    cache: Option<&'a Cache>,
}
impl<'a> TestSources<'a> {
    pub(crate) fn new(
        files: &'a BTreeMap<String, crate::snapshot::File>,
        cache: Option<&'a Cache>,
    ) -> Self {
        Self {
            files,
            cache,
            index: OnceLock::new(),
        }
    }
    pub(crate) fn parse(
        &self,
        path: &str,
        bytes: &[u8],
        deadline: Instant,
    ) -> Result<Option<Arc<Structure>>> {
        check_deadline(path, deadline)?;
        if !path.ends_with(".java") || !bytes.contains(&b'@') {
            return parse_cached(self.cache, path, bytes, deadline);
        }
        let index = self
            .index
            .get_or_init(|| {
                Index::collect(self.files, self.cache, deadline)
                    .map_err(|error| format!("{error:#}"))
            })
            .as_ref()
            .map_err(|message| anyhow::anyhow!("{message}"))?;
        match self.cache {
            Some(cache) => cache.parse_in(path, bytes, deadline, Some(index)),
            None => parse_in(path, bytes, deadline, Some(index)).map(|view| view.map(Arc::new)),
        }
    }
}

pub(crate) fn parse_cached(
    cache: Option<&Cache>,
    path: &str,
    bytes: &[u8],
    deadline: Instant,
) -> Result<Option<Arc<Structure>>> {
    match cache {
        Some(cache) => cache.parse_before(path, bytes, deadline),
        None => parse_before(path, bytes, deadline).map(|view| view.map(Arc::new)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    fn deadline() -> Instant {
        Instant::now() + Duration::from_secs(10)
    }

    #[test]
    fn complete_symbol_sets_only_prove_absence_on_exact_inputs() {
        let cache = Cache::default();
        let bytes = b"x = 1\n";
        let tree = review::parse(bytes, "python", "a.py", deadline()).unwrap();
        let scan = |path, language, bytes: &[u8], kinds: &[&str]| {
            NodeScan::prepare(Some(&cache), path, language, bytes, deadline(), kinds).unwrap()
        };
        let missing = &["except_clause"];
        let start = || scan("a.py", "python", bytes, missing);
        let lines = BTreeSet::from([1]);
        for (when, work) in [(Instant::now(), 0), (deadline(), review::MAX_WORK)] {
            assert!(
                start()
                    .unwrap()
                    .view(&tree, bytes, &lines, when, work, missing)
                    .is_err()
            );
            assert!(cache.state.lock().unwrap().symbols.is_empty());
        }
        let view = start()
            .unwrap()
            .view(&tree, bytes, &lines, deadline(), 0, missing)
            .unwrap();
        assert!(view.nodes.is_empty());
        assert!(start().is_none());
        assert!(scan("a.py", "python", bytes, &["except_clause", "assignment"]).is_some());
        assert!(scan("a.py", "python", b"x = 2\n", missing).is_some());
        assert!(scan("b.py", "python", bytes, missing).is_some());
        assert!(scan("a.py", "go", bytes, missing).is_some());
        assert!(scan("a.py", "python", bytes, &[]).is_some());
        assert!(
            NodeScan::prepare(
                Some(&cache),
                "a.py",
                "python",
                bytes,
                Instant::now(),
                missing
            )
            .is_err()
        );
        let mut state = cache.state.lock().unwrap();
        assert_eq!(state.symbols.len(), 1);
        assert!(reserve(&mut state, MAX_BYTES, MAX_ENTRIES, MAX_BYTES));
        assert!(state.symbols.is_empty());
        drop(state);
        assert!(start().is_some());
    }

    #[test]
    fn review_reuse_requires_the_same_grammar_path_and_content_in_one_check() {
        let cache = Cache::default();
        let parses = std::cell::Cell::new(0);
        let load = |cache: &Cache, path: &str, language: &'static str, bytes: &[u8]| {
            review_tree(Some(cache), path, language, bytes, deadline(), || {
                parses.set(parses.get() + 1);
                super::super::review::parse(bytes, language, path, deadline())
            })
            .unwrap()
        };
        let first = load(&cache, "a.py", "python", b"x = 1\n");
        let again = load(&cache, "a.py", "python", b"x = 1\n");
        assert_eq!(
            first.tree.root_node().to_sexp(),
            again.tree.root_node().to_sexp()
        );
        assert_eq!(parses.get(), 1);
        load(&cache, "a.py", "typescript", b"x = 1\n");
        load(&cache, "a.py", "python", b"x = 2\n");
        load(&cache, "b.py", "python", b"x = 1\n");
        load(&Cache::default(), "a.py", "python", b"x = 1\n");
        assert_eq!(parses.get(), 5);
        assert!(
            review_tree(
                Some(&cache),
                "a.py",
                "python",
                b"x = 1\n",
                Instant::now(),
                || unreachable!()
            )
            .is_err()
        );
        let mut state = cache.state.lock().unwrap();
        assert_eq!(state.trees.len(), 4);
        assert!(!reserve(&mut state, MAX_BYTES + 1, MAX_ENTRIES, MAX_BYTES));
        assert!(!reserve(&mut state, 1, 0, MAX_BYTES));
        assert!(reserve(&mut state, MAX_BYTES, MAX_ENTRIES, MAX_BYTES));
        assert!(state.trees.is_empty());
        assert_eq!(state.bytes, MAX_BYTES);
    }

    #[test]
    fn strict_review_never_reuses_recovered_or_failed_shell_syntax() {
        let cache = Cache::default();
        let bytes = b"[[$a == $b]]";
        let recovered = review_tree(Some(&cache), "x.sh", "shell", bytes, deadline(), || {
            super::super::review::parse_shell_comparisons(bytes, "x.sh", deadline()).map(
                |(tree, work)| {
                    assert!(work > 0);
                    tree
                },
            )
        })
        .unwrap();
        assert!(recovered.tree.root_node().has_error());
        assert!(
            review_tree(Some(&cache), "x.sh", "shell", bytes, deadline(), || {
                super::super::review::parse(bytes, "shell", "x.sh", deadline())
            })
            .is_err()
        );
        assert!(cache.state.lock().unwrap().trees.is_empty());
    }

    #[test]
    fn syntax_reuse_is_bound_to_path_content_and_invocation() {
        let cache = Cache::default();
        let source = b"#[test]\nfn verifies_contract() {}\n";
        let first = cache
            .parse_before("tests/a.rs", source, deadline())
            .unwrap()
            .unwrap();
        let again = cache
            .parse_before("tests/a.rs", source, deadline())
            .unwrap()
            .unwrap();
        assert!(Arc::ptr_eq(&first, &again));
        let changed = cache
            .parse_before(
                "tests/a.rs",
                b"#[test]\nfn changed_contract() {}\n",
                deadline(),
            )
            .unwrap()
            .unwrap();
        assert_eq!(changed.tests[0].name, "changed_contract");
        assert!(!Arc::ptr_eq(&first, &changed));
        let renamed = cache
            .parse_before("tests/b.rs", source, deadline())
            .unwrap()
            .unwrap();
        assert!(!Arc::ptr_eq(&first, &renamed));
        let other_run = Cache::default()
            .parse_before("tests/a.rs", source, deadline())
            .unwrap()
            .unwrap();
        assert!(!Arc::ptr_eq(&first, &other_run));
        assert!(
            cache
                .parse_before("tests/a.rs", source, Instant::now())
                .is_err()
        );
    }

    #[test]
    fn syntax_errors_are_not_cached_as_success_and_unsupported_files_stay_absent() {
        let cache = Cache::default();
        for _ in 0..2 {
            assert!(
                cache
                    .parse_before("bad.py", b"def broken(\n", deadline())
                    .is_err()
            );
        }
        assert!(
            cache
                .parse_before("binary.rs", b"\xff", deadline())
                .is_err()
        );
        assert!(
            cache
                .parse_before("notes.txt", b"hello", deadline())
                .unwrap()
                .is_none()
        );
        assert!(cache.state.lock().unwrap().entries.is_empty());
    }

    #[test]
    fn python_resolutions_share_only_complete_calls_on_the_same_input_and_budget() {
        let cache = Cache::default();
        let path = "test_a.py";
        let input = b"print(eval(data))";
        let fail = || anyhow::bail!("unfinished traversal");
        assert!(python_calls(Some(&cache), path, input, deadline(), fail).is_err());
        assert!(cache.state.lock().unwrap().python.is_empty());
        let load = || {
            let review = super::super::review::parse(input, "python", path, deadline())?;
            let view = super::super::review::View::for_kinds(
                &review,
                input,
                &Default::default(),
                deadline(),
                0,
                super::super::python_calls::KINDS,
            )?;
            super::super::python_calls::resolve(&view)
        };
        let calls = python_calls(Some(&cache), path, input, deadline(), load).unwrap();
        assert_eq!(calls.len(), 2);
        let hit = python_calls(Some(&cache), path, input, deadline(), fail).unwrap();
        assert!(Arc::ptr_eq(&calls, &hit));
        assert!(python_calls(None, path, input, deadline(), fail).is_err());
        assert!(python_calls(Some(&cache), "test_b.py", input, deadline(), fail).is_err());
        assert!(python_calls(Some(&cache), path, b"other()", deadline(), fail).is_err());
        assert!(python_calls(Some(&cache), path, input, Instant::now(), fail).is_err());
        let mut state = cache.state.lock().unwrap();
        assert!(state.bytes > std::mem::size_of_val(calls.as_ref()));
        assert!(reserve(&mut state, MAX_BYTES, MAX_ENTRIES, MAX_BYTES));
        assert!(state.python.is_empty());
        assert_eq!(state.bytes, MAX_BYTES);
    }

    #[test]
    fn changed_calls_require_the_same_edits_and_only_retain_complete_evidence() {
        let cache = Cache::default();
        let path = "a.ts";
        let input = b"new Function();\nrun();\n";
        let rows = BTreeSet::from([1, 2]);
        let load = |path: &str, language, bytes: &[u8], lines: &BTreeSet<usize>, time| {
            changed_calls(Some(&cache), path, language, bytes, lines, time, || {
                anyhow::bail!("unfinished traversal")
            })
        };
        assert!(load(path, "typescript", input, &rows, deadline()).is_err());
        let first = changed_calls(
            Some(&cache),
            path,
            "typescript",
            input,
            &rows,
            deadline(),
            || {
                let tree =
                    review_tree(Some(&cache), path, "typescript", input, deadline(), || {
                        review::parse(input, "typescript", path, deadline())
                    })?;
                let view = review::View::new(&tree.tree, input, &rows, deadline())?;
                crate::source_analysis::typescript_calls::resolve(&view)
            },
        )
        .unwrap();
        assert_eq!(first.len(), 1);
        let cached = load(path, "typescript", input, &rows, deadline()).unwrap();
        assert!(Arc::ptr_eq(&first, &cached));
        assert!(load(path, "typescript", input, &rows, Instant::now()).is_err());
        assert!(load(path, "typescript", input, &[1, 3].into(), deadline()).is_err());
        assert!(load(path, "typescript", b"f()", &rows, deadline()).is_err());
        assert!(load("b.ts", "typescript", input, &rows, deadline()).is_err());
        assert!(load(path, "python", input, &rows, deadline()).is_err());
        let large = (1..=65_537).collect();
        let all = changed_calls(
            Some(&cache),
            path,
            "typescript",
            input,
            &large,
            deadline(),
            || Ok(vec![]),
        )
        .unwrap();
        assert!(all.is_empty());
        assert!(load(path, "typescript", input, &large, deadline()).is_err());
        let bytes = vec![b' '; review::MAX_BYTES + 1];
        assert!(
            load(path, "typescript", &bytes, &rows, deadline())
                .unwrap_err()
                .to_string()
                .contains("4 MiB")
        );
        let mut state = cache.state.lock().unwrap();
        assert_eq!(state.changed.len(), 1);
        assert!(reserve(&mut state, 1, 1, MAX_BYTES));
        assert!(state.changed.is_empty());
        assert!(state.trees.is_empty());
        assert_eq!(state.bytes, 1);
    }

    #[test]
    fn native_facts_survive_tree_eviction_but_never_cross_inputs_or_deadlines() {
        let cache = Cache::default();
        let path = "api.h";
        let input = b"int f() { return 7; }\n";
        let edits = BTreeSet::from([1]);
        let lookup = |name: &str, language, bytes: &[u8], lines: &BTreeSet<usize>, time| {
            native_facts(Some(&cache), name, language, bytes, lines, time, || {
                anyhow::bail!("expected a cache hit")
            })
        };
        assert!(lookup(path, "cpp", input, &edits, deadline()).is_err());
        assert!(cache.state.lock().unwrap().native.is_empty());
        let first = native_facts(Some(&cache), path, "cpp", input, &edits, deadline(), || {
            let parsed = review_tree(Some(&cache), path, "cpp", input, deadline(), || {
                review::parse(input, "cpp", path, deadline())
            })?;
            let mut facts = NativeFacts {
                visited: parsed.native_positions(deadline())?.visited,
                ..Default::default()
            };
            // Empty groups with reserved capacity must still pay for storage.
            facts.groups[0].sites.reserve(40);
            Ok(facts)
        })
        .unwrap();
        {
            let mut state = cache.state.lock().unwrap();
            assert_eq!((state.native.len(), state.trees.len()), (1, 1));
            let charge = state.native.values().next().unwrap().1;
            assert!(charge > first.retained_bytes());
            assert!(
                first.retained_bytes()
                    >= size_of::<NativeFacts>() + 40 * size_of::<review::NativeSite>()
            );
            // Evict only the tree. This reservation never leaves the test.
            assert!(reserve(&mut state, 1, 2, MAX_BYTES));
            assert!(state.trees.is_empty());
            assert_eq!(state.bytes, charge + 1);
        }
        let hit = lookup(path, "cpp", input, &edits, deadline()).unwrap();
        assert!(Arc::ptr_eq(&first, &hit));
        assert!(lookup("other.h", "cpp", input, &edits, deadline()).is_err());
        assert!(lookup(path, "c", input, &edits, deadline()).is_err());
        assert!(lookup(path, "cpp", b"int f();", &edits, deadline()).is_err());
        assert!(lookup(path, "cpp", input, &[2].into(), deadline()).is_err());
        assert!(lookup(path, "cpp", input, &edits, Instant::now()).is_err());
        let mut state = cache.state.lock().unwrap();
        assert!(reserve(&mut state, 1, 1, MAX_BYTES));
        assert!(state.native.is_empty());
        assert_eq!(state.bytes, 2);
    }

    #[test]
    fn bounded_retention_evicts_facts_without_changing_their_result() {
        let view = Arc::new(
            parse_before("a.py", b"def test_one():\n    pass\n", deadline())
                .unwrap()
                .unwrap(),
        );
        let mut state = State::default();
        let key = |path: &str| (path.to_owned(), "digest".to_owned());
        retain(&mut state, key("a"), &view, 5, 2, 12);
        retain(&mut state, key("a"), &view, 5, 2, 12);
        assert_eq!(state.bytes, 5);
        retain(&mut state, key("b"), &view, 5, 2, 12);
        retain(&mut state, key("c"), &view, 5, 2, 12);
        assert_eq!(state.entries.len(), 2);
        assert!(!state.entries.contains_key(&key("a")));
        retain(&mut state, key("large"), &view, 13, 2, 12);
        assert_eq!(state.bytes, 10);
        retain(&mut state, key("d"), &view, 12, 2, 12);
        assert_eq!(state.entries.len(), 1);
        assert_eq!(state.entries[&key("d")].0.tests[0].name, "test_one");
        retain(&mut state, key("e"), &view, 1, 0, 12);
        assert_eq!(state.entries.len(), 1);
        assert!(retained_bytes(&view) > 0);
    }
}
