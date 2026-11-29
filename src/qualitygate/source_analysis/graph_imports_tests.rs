use super::*;
use crate::snapshot::{File, Identity};

pub(crate) fn snapshot(files: &[(&str, &str)]) -> Snapshot {
    Snapshot {
        root: ".".into(),
        scope_evidence: Default::default(),
        identity: Identity {
            mode: "staged".into(),
            base: "base".into(),
            head: "head".into(),
            content_digest: "fixture".into(),
            verification_digest: None,
            merge_request: None,
        },
        files: files
            .iter()
            .map(|(name, source)| {
                (
                    (*name).into(),
                    File {
                        bytes: source.as_bytes().to_vec(),
                        executable: false,
                    },
                )
            })
            .collect(),
        base_files: Default::default(),
        changes: Default::default(),
        path_filter: None,
        commits: vec![],
    }
}

fn events(snapshot: &Snapshot, source: &str) -> Vec<(usize, String)> {
    let mut seen = Vec::new();
    scan(
        snapshot,
        |_| true,
        Instant::now() + Duration::from_secs(3),
        |_| Ok(()),
        |e| {
            if e.source == source {
                let value = match e.target {
                    Resolution::Internal(p) => p.to_owned(),
                    Resolution::Package(ps) => ps.join(","),
                    Resolution::Unresolved => "?".to_owned(),
                    Resolution::External => "external".to_owned(),
                };
                seen.push((e.range.start_line, value));
            }
            Ok(())
        },
    )
    .unwrap();
    seen
}
fn targets(snapshot: &Snapshot, source: &str) -> Vec<String> {
    events(snapshot, source)
        .into_iter()
        .map(|(_, p)| p)
        .collect()
}

#[test]
fn javascript_graph_keeps_order_reexports_commonjs_dynamic_and_unknown_aliases() {
    let s = snapshot(&[
        (
            "app/a.ts",
            r#"import * as ns from "./b.js"; export {v} from "../c";
import("./b.js"); import(which); require("./b.js");
import "node:fs"; import "@project/private"; import "./missing"; import "../../c.js";
export * from "../c"; import X = require("./b.js");"#,
        ),
        ("app/b.js", "export const v=1;"),
        ("c.ts", "export const v=2;"),
        (
            "app/local.cjs",
            "function run(require) { return require('./b.js'); }",
        ),
    ]);
    assert_eq!(
        events(&s, "app/a.ts"),
        [
            (1, "app/b.js"),
            (1, "c.ts"),
            (2, "app/b.js"),
            (2, "?"),
            (2, "app/b.js"),
            (3, "external"),
            (3, "?"),
            (3, "?"),
            (3, "?"),
            (4, "c.ts"),
            (4, "app/b.js"),
        ]
        .map(|(line, p)| (line, p.to_owned()))
    );
    assert_eq!(targets(&s, "app/local.cjs"), ["?"]);
}

#[test]
fn javascript_ambiguous_candidates_and_package_metadata_are_unresolved() {
    let s = snapshot(&[
        (
            "x.ts",
            "import './a'; import './dir'; import './pkg'; import './z.js';",
        ),
        ("a.js", ""),
        ("a.ts", ""),
        ("dir/index.mjs", ""),
        ("pkg/index.js", ""),
        ("pkg/package.json", "{}"),
        ("z.ts", ""),
    ]);
    assert_eq!(targets(&s, "x.ts"), ["?", "dir/index.mjs", "?", "?"]);
}

#[test]
fn java_uses_top_level_type_declarations_with_duplicate_and_wildcard_gaps() {
    let s = snapshot(&[
        (
            "A.java",
            "import static p.Owner.x; import p.Owner.Inner; import static p.Owner.*; import p.*; import dup.X; import p.Owner.Unknown; import unknown.X; import java.util.List; class A {}",
        ),
        (
            "unexpected/place/Names.java",
            "package p; @interface Ann {} class Owner { static int x; static class Inner {} }",
        ),
        ("one/X.java", "package dup; class X {}"),
        ("two/X.java", "package dup; class X {}"),
    ]);
    assert_eq!(
        targets(&s, "A.java"),
        [
            "unexpected/place/Names.java",
            "unexpected/place/Names.java",
            "unexpected/place/Names.java",
            "?",
            "?",
            "?",
            "?",
            "external"
        ]
    );
}

#[test]
fn go_target_is_the_full_non_test_package_and_stays_inside_the_originating_module() {
    let s = snapshot(&[
        ("proj/go.mod", "module example.test/proj // main module\n"),
        (
            "proj/main.go",
            "package main\nimport (\n alias \"example.test/proj/p\"\n . `fmt`\n _ \"example.test/proj/missing\"\n \"example.test/proj/other/p\"\n \"elsewhere.test/a\"\n)\n",
        ),
        ("proj/p/a.go", "package p"),
        ("proj/p/b.go", "package p"),
        ("proj/p/b_test.go", "package p_test"),
        ("proj/p/_ignored.go", "package ignored"),
        ("proj/other/go.mod", "module separate.test/other"),
        ("proj/other/p/p.go", "package p"),
        ("loose.go", "package a\n import \"p\""),
    ]);
    assert_eq!(
        targets(&s, "proj/main.go"),
        ["proj/p/a.go,proj/p/b.go", "external", "?", "?", "?"]
    );
    assert_eq!(targets(&s, "loose.go"), ["?"]);
}

#[test]
fn python_separates_module_file_from_ambiguous_package_exports_and_dynamic_imports() {
    let s = snapshot(&[
        ("src/pkg/__init__.py", "# inert\n"),
        ("src/pkg/b.py", ""),
        ("src/pkg/c.py", ""),
        ("src/pkg/nested/__init__.py", "def __getattr__(n): return 0"),
        ("src/pkg/nested/d.py", ""),
        (
            "src/pkg/a.py",
            "from . import b, c as x\nfrom pkg.b import symbol\nfrom .nested import d\nfrom pkg import *\nfrom .b import *\nimport sys, b as other\nfrom __future__ import annotations\nimportlib . import_module(target)\nfrom ...outside import missing",
        ),
        ("plain.py", "from . import sibling\nimport missing.mod"),
        ("sibling.py", ""),
    ]);
    assert_eq!(
        targets(&s, "src/pkg/a.py"),
        [
            "src/pkg/b.py",
            "src/pkg/c.py",
            "src/pkg/b.py",
            "?",
            "?",
            "src/pkg/b.py",
            "external",
            "?",
            "external",
            "?",
            "?"
        ]
    );
    assert_eq!(targets(&s, "plain.py"), ["?", "?"]);
}

#[test]
fn unsupported_code_unparseable_sources_and_abort_callbacks_are_incomplete() {
    let s = snapshot(&[("src/main.c", "#include \"lib.h\""), ("guide.md", "# Docs")]);
    let deadline = Instant::now() + Duration::from_secs(2);
    let kotlin = snapshot(&[("src/K.kt", "import p.Dependency")]);
    let error = scan(&kotlin, |_| true, deadline, |_| Ok(()), |_| Ok(())).unwrap_err();
    assert!(error.to_string().contains("src/K.kt"));
    assert!(
        scan(&s, |_| true, deadline, |_| Ok(()), |_| Ok(()))
            .unwrap_err()
            .to_string()
            .contains("Unsupported")
    );
    scan(
        &s,
        |p| p.ends_with(".md"),
        deadline,
        |_| anyhow::bail!("unexpected"),
        |_| anyhow::bail!("unexpected"),
    )
    .unwrap();
    let s = snapshot(&[("x.py", "if ???")]);
    assert!(
        scan(&s, |_| true, deadline, |_| Ok(()), |_| Ok(()))
            .unwrap_err()
            .to_string()
            .contains("parsed completely")
    );
    assert!(
        scan(
            &s,
            |_| true,
            deadline,
            |_| anyhow::bail!("stop"),
            |_| Ok(())
        )
        .unwrap_err()
        .to_string()
        .contains("stop")
    );
    let s = snapshot(&[("a.js", "import './a.js'")]);
    assert!(
        scan(
            &s,
            |_| true,
            deadline,
            |_| Ok(()),
            |_| anyhow::bail!("stop")
        )
        .is_err()
    );
    assert!(scan(&s, |_| true, Instant::now(), |_| Ok(()), |_| Ok(())).is_err());
}

#[test]
fn syntax_observation_and_retained_text_budgets_are_checked_during_extraction() {
    let time = Instant::now() + Duration::from_secs(2);
    let source = b"import './ok.js'; import './second.js';";
    let mut one = FileFacts::new(1, 1000, time);
    assert!(
        parse("x.js", "typescript", source, &mut one)
            .unwrap_err()
            .to_string()
            .contains("graph budget exceeded: import observations")
    );
    let mut short = FileFacts::new(10, 2, time);
    assert!(
        parse("x.js", "typescript", source, &mut short)
            .unwrap_err()
            .to_string()
            .contains("graph budget exceeded: retained fact text")
    );
    let s = snapshot(&[("docs.md", "ok")]);
    let mut invalid = s;
    invalid.files.insert(
        "x.js".into(),
        File {
            bytes: vec![0xff],
            executable: false,
        },
    );
    assert!(
        scan(&invalid, |_| true, time, |_| Ok(()), |_| Ok(()))
            .unwrap_err()
            .to_string()
            .contains("UTF-8")
    );
}

#[test]
fn duplicates_across_python_module_and_package_leave_an_explicit_gap() {
    let s = snapshot(&[
        (
            "consumer.py",
            "import pkg\nfrom pkg import x\nimport pkg.nested",
        ),
        ("pkg.py", ""),
        ("pkg/__init__.py", ""),
        ("pkg/x.py", ""),
        ("pkg/nested.py", ""),
    ]);
    assert_eq!(targets(&s, "consumer.py"), ["?", "?", "?"]);
}

#[test]
fn go_module_overrides_and_workspace_do_not_guess_a_physical_directory() {
    let files = [
        (
            "go.mod",
            "module example.test/proj\nrequire (\n example.test/proj/nested v1.0.0\n)\n",
        ),
        (
            "main.go",
            "package main\nimport (\n _ \"example.test/proj/nested/api\"\n _ \"example.test/proj/other\"\n)",
        ),
        ("nested/api/x.go", "package api"),
        ("other/x.go", "package other"),
    ];
    let mut s = snapshot(&files);
    assert_eq!(targets(&s, "main.go"), ["?", "other/x.go"]);
    s.files.insert(
        "go.work".into(),
        File {
            bytes: b"go 1.23\nuse .".to_vec(),
            executable: false,
        },
    );
    assert_eq!(targets(&s, "main.go"), ["?", "?"]);
}

#[test]
fn commonjs_parentheses_preserve_the_callee_and_directories_never_choose_sibling_files() {
    let mut s = snapshot(&[
        (
            "a.cjs",
            "((require))(( './b.cjs' )); (require)('./d/'); require('./d/.'); require('./only');",
        ),
        ("b.cjs", ""),
        ("d.js", ""),
        ("only.ts", ""),
        ("m.mjs", "import('./'); import('./d/'); import './d';"),
        (
            "shadow.cjs",
            "function f(require){return (require)('./b.cjs');}",
        ),
        ("src.ts", "import './d.js';"),
    ]);
    assert_eq!(targets(&s, "a.cjs"), ["b.cjs", "?", "?", "?"]);
    assert_eq!(targets(&s, "m.mjs"), ["?", "?", "?"]);
    assert_eq!(targets(&s, "shadow.cjs"), ["?"]);
    assert_eq!(targets(&s, "src.ts"), ["d.js"]);
    s.files.insert(
        "d/index.js".into(),
        File {
            bytes: vec![],
            executable: false,
        },
    );
    s.files.insert(
        "d.ts".into(),
        File {
            bytes: vec![],
            executable: false,
        },
    );
    assert_eq!(
        targets(&s, "a.cjs"),
        ["b.cjs", "d/index.js", "d/index.js", "?"]
    );
    assert_eq!(targets(&s, "src.ts"), ["?"]);
}

#[test]
fn production_source_limit_rejects_the_10001st_scoped_source_before_parsing_it() {
    let mut repo = snapshot(&[]);
    for i in 0..MAX_FILES {
        repo.files.insert(
            format!("f{i:05}.ts"),
            File {
                bytes: Vec::new(),
                executable: false,
            },
        );
    }
    // A syntax error here must never replace the file-limit error.
    repo.files.insert(
        "last.ts".into(),
        File {
            bytes: vec![0xff],
            executable: false,
        },
    );
    let mut visited = 0;
    let error = scan(
        &repo,
        |_| true,
        Instant::now() + Duration::from_secs(30),
        |_| {
            visited += 1;
            Ok(())
        },
        |_| Ok(()),
    )
    .unwrap_err();
    assert_eq!(visited, MAX_FILES + 1);
    assert_eq!(error.to_string(), "graph budget exceeded: source files");
}

#[test]
fn production_import_limit_is_shared_across_sources_and_fails_before_any_publication() {
    let mut repo = snapshot(&[]);
    // Each source fits the parser's work and byte ceilings. Together they
    // exhaust the global observation budget, which must survive file boundaries.
    let imports = format!(
        "import {}\n",
        std::iter::repeat_n("module", 1000)
            .collect::<Vec<_>>()
            .join(", ")
    );
    for i in 0..100 {
        repo.files.insert(
            format!("f{i}.py"),
            File {
                bytes: imports.as_bytes().to_vec(),
                executable: false,
            },
        );
    }
    repo.files.insert(
        "last.py".into(),
        File {
            bytes: b"import final_module\n".to_vec(),
            executable: false,
        },
    );
    let mut files = 0;
    let mut published = 0;
    let error = scan(
        &repo,
        |_| true,
        Instant::now() + Duration::from_secs(30),
        |_| {
            files += 1;
            Ok(())
        },
        |_| {
            published += 1;
            Ok(())
        },
    )
    .unwrap_err();
    assert_eq!(files, 101);
    assert_eq!(published, 0);
    assert_eq!(
        error.to_string(),
        "graph budget exceeded: import observations"
    );
}

#[test]
fn escaping_and_computed_specifiers_stay_unresolved_in_tsx_and_malformed_go_manifests() {
    let repo = snapshot(&[
        (
            "app/Component.tsx",
            r#"import React from "library"; const x=<div/>; import(`./${x}`); require('../escape/../../outside.js'); import("./\\u0061.js");"#,
        ),
        ("go.mod", "module name\nmodule conflicting\n"),
        ("x.go", "package x\nimport \"name/internal\""),
        ("internal/member.go", "package internal"),
    ]);
    assert_eq!(targets(&repo, "app/Component.tsx"), ["?", "?", "?", "?"]);
    assert_eq!(targets(&repo, "x.go"), ["?"]);
}

#[test]
fn python_future_imports_honor_a_real_local_standard_library_override() {
    let mut repo = snapshot(&[
        ("src/pkg/__init__.py", ""),
        (
            "src/pkg/run.py",
            "from __future__ import annotations\nimport __future__\n",
        ),
    ]);
    assert_eq!(targets(&repo, "src/pkg/run.py"), ["external", "external"]);
    repo.files.insert(
        "src/__future__.py".into(),
        File {
            bytes: b"annotations='local'".to_vec(),
            executable: false,
        },
    );
    assert_eq!(
        targets(&repo, "src/pkg/run.py"),
        ["src/__future__.py", "src/__future__.py"]
    );
}

#[test]
fn unrelated_go_manifest_size_cannot_block_a_scoped_package() {
    let mut repo = snapshot(&[
        ("local/go.mod", "module local.test/app"),
        ("local/a.go", "package a\nimport \"local.test/app/lib\""),
        ("local/lib/b.go", "package lib"),
    ]);
    repo.files.insert(
        "outside/go.mod".into(),
        File {
            bytes: vec![0; 1024 * 1024 + 1],
            executable: false,
        },
    );
    let mut seen = Vec::new();
    scan(
        &repo,
        |p| p.starts_with("local/"),
        Instant::now() + Duration::from_secs(2),
        |_| Ok(()),
        |e| {
            if let Resolution::Package(members) = e.target {
                seen.extend(members.iter().map(|p| p.to_string()));
            }
            Ok(())
        },
    )
    .unwrap();
    assert_eq!(seen, ["local/lib/b.go"]);
}
