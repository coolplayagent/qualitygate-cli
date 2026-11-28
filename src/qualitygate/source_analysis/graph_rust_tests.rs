use super::*;
use std::time::Duration;

fn imports(files: &[(&str, &str)]) -> Result<Vec<(String, usize, String)>> {
    let snapshot = super::super::graph_imports::tests::snapshot(files);
    let mut edges = Vec::new();
    super::super::graph_imports::scan(
        &snapshot,
        |p| p.ends_with(".rs"),
        Instant::now() + Duration::from_secs(20),
        |_| Ok(()),
        |event| {
            let target = match event.target {
                Resolution::External => "external",
                Resolution::Unresolved => "unresolved",
                Resolution::Internal(path) => path,
                Resolution::Package(_) => panic!("a Rust use cannot resolve to a Go package"),
            };
            edges.push((
                event.source.to_owned(),
                event.range.start_line,
                target.into(),
            ));
            Ok(())
        },
    )?;
    edges.sort();
    Ok(edges)
}

#[test]
fn custom_crate_root_and_nested_module_declarations_resolve_use_trees() {
    let files = [
        (
            "Cargo.toml",
            "[package]\nname='demo'\nversion='0.1.0'\n[lib]\npath='code/boot.rs'\n",
        ),
        (
            "code/boot.rs",
            "#[path=\"services/api.rs\"]\nmod api;\nmod client;\nmod inline { pub struct Entry; }\n",
        ),
        ("code/services/api.rs", "pub const ID: usize = 0;"),
        (
            "code/client.rs",
            "pub use crate::api::{self as team, ID};\nmod nested { use super::super::inline::Entry; }\nuse std::fmt;\nuse unknown::Thing;\ninclude!(env!(\"INPUT\"));\nuse crate::missing::ID;\nmod child;\nuse self::child::*;\n",
        ),
        ("code/client/child/mod.rs", "use super::super::api::ID;"),
    ];
    let rows = imports(&files).unwrap();
    let expected = [
        ("code/client.rs", 1, "code/services/api.rs"),
        ("code/client.rs", 1, "code/services/api.rs"),
        ("code/client.rs", 2, "code/boot.rs"),
        ("code/client.rs", 3, "external"),
        ("code/client.rs", 4, "unresolved"),
        ("code/client.rs", 5, "unresolved"),
        ("code/client.rs", 6, "unresolved"),
        ("code/client.rs", 8, "code/client/child/mod.rs"),
        ("code/client/child/mod.rs", 1, "code/services/api.rs"),
    ];
    assert_eq!(
        rows,
        expected.map(|(p, line, target)| (p.to_owned(), line, target.to_owned()))
    );
}

#[test]
fn ambiguous_or_missing_modules_and_unbound_sources_remain_unresolved() {
    let rows=imports(&[
        ("w/Cargo.toml","[package]\nname='app'\nversion='1.0.0'\nautobins=false\n[[bin]]\nname='special'\npath='custom.rs'\n"),
        ("w/custom.rs", "mod dup;\nuse crate::dup;\n#[cfg_attr(test, path=\"mock.rs\")] mod switch;\nuse crate::switch;\n#[path=\"../../escape.rs\"] mod escaped;\nuse crate::escaped;\nuse super::absent;\nuse crate::Api;\npub struct Api;\n"),
        ("w/dup.rs",""),("w/dup/mod.rs",""),("w/switch.rs",""),("w/src/main.rs","use crate::Api;"),
        ("orphan.rs","use self::Foo;"),
    ]).unwrap();
    assert_eq!(rows.iter().filter(|(_, _, t)| t == "unresolved").count(), 6);
    assert!(rows.contains(&("w/custom.rs".into(), 8, "w/custom.rs".into())));
}

#[test]
fn invalid_or_oversized_manifests_fail_only_when_needed_by_rust_sources() {
    assert!(
        imports(&[
            ("Cargo.toml", "not toml = ["),
            ("src/lib.rs", "use self::A;")
        ])
        .is_err()
    );
    let big = " ".repeat(1024 * 1024 + 1);
    assert!(
        imports(&[("Cargo.toml", &big), ("src/lib.rs", "")])
            .unwrap_err()
            .to_string()
            .contains("graph budget exceeded")
    );
    assert!(imports(&[("Cargo.toml", &big)]).unwrap().is_empty());
    assert_eq!(
        imports(&[
            ("Cargo.toml", "[workspace]"),
            ("src/lib.rs", "use crate::A;")
        ])
        .unwrap()[0]
            .2,
        "unresolved"
    );
}

#[test]
fn lexical_paths_stay_in_the_repository() {
    assert_eq!(
        join("src/inside", "../shared/./api.rs").as_deref(),
        Some("src/shared/api.rs")
    );
    for path in ["../outside", "/outside", r"C:\outside"] {
        assert!(join("", path).is_none());
    }
}

#[test]
fn aliases_shadow_standard_crate_names_and_ambiguous_crate_origins_are_unknown() {
    let manifest = "[package]\nname='sample'\nversion='1.0.0'\n";
    let rows = imports(&[
        ("Cargo.toml", manifest),
        ("src/main.rs", "mod shared;"),
        (
            "src/lib.rs",
            "mod shared;\nmod provider;\nuse alloc::vec;\nuse core::fmt;\nuse std::fmt;",
        ),
        (
            "src/provider.rs",
            "pub struct Entry;\nuse self::Entry as std;\nextern crate elsewhere as core;",
        ),
        ("src/shared.rs", "use crate::shared;"),
    ])
    .unwrap();
    assert_eq!(
        rows,
        [
            ("src/lib.rs", 3, "external"),
            ("src/lib.rs", 4, "unresolved"),
            ("src/lib.rs", 5, "unresolved"),
            ("src/provider.rs", 2, "src/provider.rs"),
            ("src/provider.rs", 3, "unresolved"),
            ("src/shared.rs", 1, "unresolved"),
        ]
        .map(|(p, line, target)| (p.to_owned(), line, target.to_owned()))
    );
}

#[test]
fn conflicting_and_unsupported_module_attributes_do_not_bind_a_similarly_named_target() {
    let rows = imports(&[
        ("Cargo.toml", "[package]\nname='paths'\nversion='1.0.0'"),
        ("src/lib.rs", concat!(
            "#[doc(hidden)]\n// preserve the module attribute\n#[path=\"alt.rs\"] mod renamed;\n",
            "#[path=\"alt.rs\"] #[path=\"other.rs\"] mod twice;\n",
            "#[path=r\"alt.rs\"] mod raw;\n",
            "#[path=\"alt.rs\"] mod redirected_inline { pub struct T; }\n",
            "mod nested { #[path=\"deep.rs\"] mod item; }\n",
            "use crate::renamed::*;\nuse crate::twice;\nuse crate::raw;\n",
            "use crate::redirected_inline::T;\nuse crate::nested::item;\n",
            "mod child { use super::super::missing; }\n",
            "fn f() { mod scoped { use self::X; } }\n"
        )),
        ("src/alt.rs", ""), ("src/other.rs", ""), ("src/nested/deep.rs", ""),
    ]).unwrap();
    let targets: Vec<_> = rows.iter().map(|(_, _, target)| target.as_str()).collect();
    assert_eq!(
        targets,
        [
            "src/alt.rs",
            "unresolved",
            "unresolved",
            "unresolved",
            "src/nested/deep.rs",
            "unresolved",
            "unresolved"
        ]
    );
}

#[test]
fn conflicting_reachable_declarations_and_spaced_wildcard_qualifiers_remain_unknown() {
    let rows = imports(&[
        ("Cargo.toml", "[package]\nname='conflicts'\nversion='1.0.0'"),
        ("src/lib.rs", concat!(
            "mod one;\n#[path=\"two.rs\"] mod one;\nmod group { pub struct T; }\n",
            "use crate::one;\nuse crate::group::{ /* comment */ self as grp, self :: child::* };\n",
            "#[path=\"lib.rs\"] mod recursive;\n"
        )), ("src/one.rs",""), ("src/two.rs","")
    ]).unwrap();
    assert!(rows.iter().all(|(_, _, target)| target == "unresolved"));
    let rows = imports(&[
        ("Cargo.toml", "[package]\nname='groups'\nversion='1.0.0'"),
        ("src/lib.rs","mod group { pub struct T; }\nuse crate::group::{ /* comment */ self as grp, self :: child::* };\n")
    ]).unwrap();
    assert_eq!(
        rows.iter()
            .filter(|(_, _, path)| path == "src/lib.rs")
            .count(),
        1
    );
    assert_eq!(
        rows.iter()
            .filter(|(_, _, path)| path == "unresolved")
            .count(),
        1
    );
}

#[test]
fn cargo_dependency_aliases_can_shadow_standard_library_names() {
    let rows = imports(&[
        (
            "Cargo.toml",
            concat!(
                "[package]\nname='app'\nversion='1.0.0'\n",
                "[dependencies]\nalloc={package='local-component',path='vendor'}\n",
                "[target.'cfg(unix)'.dev-dependencies]\nstd={workspace=true}\n",
                "[build-dependencies]\ncore='1.0'\n",
            ),
        ),
        (
            "src/lib.rs",
            "use alloc::PROJECT_FLAG;\nuse core::fmt;\nuse std::io;\n",
        ),
        (
            "vendor/Cargo.toml",
            "[package]\nname='local-component'\nversion='1.0.0'",
        ),
        ("vendor/src/lib.rs", "pub const PROJECT_FLAG: bool = true;"),
    ])
    .unwrap();
    assert_eq!(rows.len(), 3);
    assert!(rows.iter().all(|(_, _, target)| target == "unresolved"));
}
