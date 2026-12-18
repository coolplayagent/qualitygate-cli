use super::*;

#[test]
fn independently_maps_rust_modules_functions_and_simple_methods() {
    let sources = BTreeMap::from([
        ("src/lib.rs".into(), b"pub fn root() {}\nmod nested { pub fn inner() {} }\nstruct Thing; impl Thing { fn method() {} }\nmod tests { fn ignored() {} }\nfn parent() { fn local() {} }\n".to_vec()),
        ("src/sub/mod.rs".into(),b"fn sub() {}".to_vec()),
        ("src/bin/probe.rs".into(),b"fn main() {}".to_vec()),
    ]);
    let inventory = rust_inventory(&sources, "", "demo").unwrap();
    let names: BTreeSet<_> = inventory
        .entities
        .iter()
        .map(|v| v.location.symbol.as_str())
        .collect();
    assert_eq!(
        names,
        BTreeSet::from([
            "demo::root",
            "demo::nested::inner",
            "demo::Thing::method",
            "demo::parent",
            "demo::sub::sub",
            "probe::main"
        ])
    );
    assert_eq!(inventory.files.len(), 3);
    assert_eq!(
        rust_inventory(
            &BTreeMap::from([("app/src/main.rs".into(), b"fn main() {}".to_vec())]),
            "app",
            "program"
        )
        .unwrap()
        .entities[0]
            .namespace,
        "program"
    );
}

#[test]
fn rejects_unparseable_ambiguous_and_unsupported_inventory() {
    for source in [
        b"fn missing(".as_slice(),
        b"fn same() {} fn same() {}",
        b"struct T<A>(A); impl<A> T<A> { fn a() {} }",
        &[255],
    ] {
        assert!(
            rust_inventory(
                &BTreeMap::from([("src/lib.rs".into(), source.to_vec())]),
                "",
                "demo"
            )
            .is_err()
        );
    }
    assert!(
        rust_inventory(
            &BTreeMap::from([("src/a.py".into(), b"pass".to_vec())]),
            "",
            "demo"
        )
        .is_err()
    );
    assert!(rust_inventory(&BTreeMap::from([("../a.rs".into(), vec![])]), "", "demo").is_err());
    assert!(
        rust_inventory(
            &BTreeMap::from([("src/a.rs".into(), vec![])]),
            "app",
            "demo"
        )
        .is_err()
    );
    assert!(rust_inventory(&BTreeMap::new(), "", "not a crate").is_err());
}

fn scan() -> Scan {
    Scan::new(Instant::now() + Duration::from_secs(30)).unwrap()
}

#[test]
fn matching_counts_do_not_hide_wrong_ranges_methods_or_module_prefixes() {
    let path = "project/src/model.rs";
    let bytes =
        b"mod z { impl Z { fn read() {} } } mod a { impl A { fn read() {} } }\nfn next() {}\n";
    let files = BTreeMap::from([(path.to_owned(), bytes.to_vec())]);
    let inventory = rust_inventory(&files, "project", "app").unwrap();
    let entries = &inventory.entities;
    assert_eq!(entries.len(), 3);
    assert_eq!(entries[0].location.symbol, "app::model::a::A::read");
    assert_eq!(entries[1].location.symbol, "app::model::z::Z::read");
    let cache = syntax::Cache::default();
    let verify = |claims: &[InventoryEntry]| {
        scan().verify(
            path,
            bytes,
            Some(&cache),
            &claims.iter().collect::<Vec<_>>(),
        )
    };
    verify(entries).unwrap();
    for fault in ["method", "name", "owner", "prefix", "range", "symbol"] {
        let mut claims = entries.clone();
        let first = &mut claims[0];
        match fault {
            "method" => {
                first.name = "write".into();
                first.location.symbol = "app::model::a::A::write".into();
            }
            "name" => first.name = "write".into(),
            "owner" => {
                first.namespace = "app::model::a::B".into();
                first.location.symbol = "app::model::a::B::read".into();
            }
            "prefix" => {
                first.namespace = "app::other::a::A".into();
                first.location.symbol = "app::other::a::A::read".into();
            }
            "range" => first.location.end_line += 1,
            _ => first.location.symbol = "read".into(),
        }
        assert!(verify(&claims).is_err(), "{fault}");
    }
    verify(entries).unwrap();
}

#[test]
fn rust_function_cache_charges_hits_and_stays_bound_to_the_exact_input() {
    let cache = syntax::Cache::default();
    let path = "src/lib.rs";
    let bytes = b"mod tests { fn ignored(){} } mod x {fn kept() {fn local() {}}} fn end(){}";
    let mut first = scan();
    let cold = first.file(path, bytes, Some(&cache)).unwrap();
    let names: Vec<_> = cold
        .entries
        .iter()
        .map(|item| item.symbol.as_str())
        .collect();
    assert_eq!(names, ["end", "x::kept"]);
    let mut again = scan();
    let warm = again.file(path, bytes, Some(&cache)).unwrap();
    assert!(Arc::ptr_eq(&cold, &warm));
    assert_eq!(first.remaining, again.remaining);
    assert_eq!(again.bytes, bytes.len());
    assert_eq!(again.functions, 2);
    assert!(!Arc::ptr_eq(
        &cold,
        &scan().file("other.rs", bytes, Some(&cache)).unwrap()
    ));
    assert!(!Arc::ptr_eq(
        &cold,
        &scan().file(path, b"fn old(){}", Some(&cache)).unwrap()
    ));
    assert!(scan().file(path, b"fn broken(", Some(&cache)).is_err());
    for fault in ["nodes", "functions", "bytes", "deadline"] {
        let mut limited = scan();
        match fault {
            "nodes" => limited.remaining = cold.visited - 1,
            "functions" => limited.functions = MAX_RECORDS - 1,
            "bytes" => limited.bytes = MAX_SOURCE_BYTES - bytes.len() + 1,
            _ => limited.deadline = Instant::now(),
        }
        assert!(limited.file(path, bytes, Some(&cache)).is_err(), "{fault}");
    }
    let mut uncached = scan();
    uncached.remaining = cold.visited - 1;
    assert!(uncached.file(path, bytes, None).is_err());
    let mut exact = scan();
    exact.remaining = cold.visited;
    exact.bytes = MAX_SOURCE_BYTES - bytes.len();
    exact.functions = MAX_RECORDS - cold.entries.len();
    assert!(Arc::ptr_eq(
        &cold,
        &exact.file(path, bytes, Some(&cache)).unwrap()
    ));
    assert_eq!(exact.remaining, 0);
}
