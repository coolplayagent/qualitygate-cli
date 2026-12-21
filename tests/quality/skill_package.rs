use pulldown_cmark::{CodeBlockKind, Event, Parser, Tag, TagEnd};
use serde::Deserialize;
use std::{
    collections::BTreeSet,
    path::{Path, PathBuf},
};

#[derive(Deserialize)]
struct CargoManifest {
    package: CargoPackage,
}

#[derive(Deserialize)]
struct CargoPackage {
    version: String,
}

#[derive(Deserialize)]
struct SkillManifest {
    name: String,
    description: String,
    metadata: SkillMetadata,
}

#[derive(Deserialize)]
struct SkillMetadata {
    version: String,
}

#[derive(Deserialize)]
struct OpenAiManifest {
    interface: SkillInterface,
    policy: SkillPolicy,
}

#[derive(Deserialize)]
struct SkillInterface {
    display_name: String,
    short_description: String,
    default_prompt: String,
}

#[derive(Deserialize)]
struct SkillPolicy {
    allow_implicit_invocation: bool,
}

fn read(root: &Path, relative: &str) -> String {
    std::fs::read_to_string(root.join(relative)).unwrap()
}

fn linked_files(package: &Path, file: &Path) -> BTreeSet<PathBuf> {
    Parser::new(&std::fs::read_to_string(file).unwrap())
        .filter_map(|event| match event {
            Event::Start(Tag::Link { dest_url, .. }) => {
                let destination = dest_url.split('#').next().unwrap();
                if destination.is_empty() {
                    return None;
                }
                let path = file
                    .parent()
                    .unwrap()
                    .join(destination)
                    .canonicalize()
                    .unwrap();
                assert!(
                    path.starts_with(package) && path.is_file(),
                    "unbundled Skill link: {destination}"
                );
                Some(path)
            }
            _ => None,
        })
        .collect()
}

fn reachable_files(package: &Path, entry: &str) -> BTreeSet<PathBuf> {
    let mut pending = vec![package.join(entry)];
    let mut reached = BTreeSet::new();
    while let Some(file) = pending.pop() {
        if reached.insert(file.clone())
            && file.extension().is_some_and(|extension| extension == "md")
        {
            pending.extend(linked_files(package, &file));
        }
    }
    reached
}

#[test]
fn skill_reachability_requires_links_and_traverses_reference_cycles() {
    let temp = tempfile::tempdir().unwrap();
    let package = temp.path().canonicalize().unwrap();
    std::fs::create_dir(package.join("references")).unwrap();
    std::fs::write(
        package.join("SKILL.md"),
        "[Workflow](references/workflow.md)\n`references/unrouted.md`\n",
    )
    .unwrap();
    std::fs::write(
        package.join("references/workflow.md"),
        "[Entry](../SKILL.md)\n[Details](details.md#contract)\n",
    )
    .unwrap();
    std::fs::write(package.join("references/details.md"), "# Contract\n").unwrap();
    std::fs::write(package.join("references/unrouted.md"), "# Unrouted\n").unwrap();
    assert_eq!(
        reachable_files(&package, "SKILL.md"),
        [
            "SKILL.md",
            "references/workflow.md",
            "references/details.md"
        ]
        .map(|file| package.join(file))
        .into_iter()
        .collect()
    );
}

fn frontmatter(text: &str) -> Result<&str, &'static str> {
    let mut lines = text.split_inclusive('\n');
    let opening = lines.next().ok_or("missing YAML frontmatter")?;
    if opening != "---\n" && opening != "---\r\n" {
        return Err("SKILL.md must begin with YAML frontmatter");
    }
    let start = opening.len();
    let mut end = start;
    for line in lines {
        if matches!(line, "---\n" | "---\r\n" | "---") {
            return Ok(&text[start..end]);
        }
        end += line.len();
    }
    Err("SKILL.md must close YAML frontmatter")
}

#[test]
fn skill_frontmatter_accepts_lf_and_crlf_without_accepting_malformed_delimiters() {
    for newline in ["\n", "\r\n"] {
        for suffix in ["", newline] {
            let yaml = format!("name: qualitygate-cli{newline}");
            let text = format!("---{newline}{yaml}---{suffix}");
            assert_eq!(frontmatter(&text), Ok(yaml.as_str()));
            let parsed: serde_norway::Value =
                serde_norway::from_str(frontmatter(&text).unwrap()).unwrap();
            assert_eq!(parsed["name"], "qualitygate-cli");
        }
    }
    for malformed in [
        "",
        "---",
        "prefix\n---\nname: skill\n---\n",
        " ---\nname: skill\n---\n",
        "---\rname: skill\r---\r",
        "---\nname: skill\n",
        "---\nname: skill\n---trailing\n",
        "---\r\nname: skill\r\n ---\r\n",
    ] {
        assert!(frontmatter(malformed).is_err(), "accepted {malformed:?}");
    }
}

#[test]
fn skill_initialization_contract_requires_auto_init_stop_and_recheck() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    let package = root.join("skills/qualitygate-cli").canonicalize().unwrap();
    // Check the authoritative workflow once, independently of router wording.
    let prerequisite = read(&package, "references/verification.md")
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ");
    for obligation in [
        "file/Git inspection or a read-only `config --show`",
        "Run this prerequisite separately",
        "ordinary `init` automatically without asking",
        "preserving any explicitly selected configuration path",
        "does not authorize `--with-checks`, rule enabling or policy adoption",
        "stop this Qualitygate verification workflow",
        "`init` cannot run, fails, or leaves the required configuration unavailable",
        "Recheck configuration availability",
        "existing valid policy does not require another `init`",
        "malformed or unreadable configuration as an error; do not overwrite",
        "present in the selected index/commit before checking",
        "Do not silently stage, commit or change the snapshot selector",
        "does not stop independently authorized implementation, repository tests or read-only discovery",
    ] {
        assert!(
            prerequisite.contains(obligation),
            "missing initialization obligation: {obligation}"
        );
    }
    for obligation in [
        "check --profile full",
        "profile: full",
        "scope: delivery",
        "scope: task",
        "never `scope: path`",
        "empty `plan.pending_delivery_checks`",
        "gate.complete: true",
        "gate.decision: pass",
        "exit code `0`",
        "all separately required repository checks pass",
    ] {
        assert!(
            prerequisite.contains(obligation),
            "missing verification boundary: {obligation}"
        );
    }
    assert!(
        linked_files(&package, &package.join("references/operations.md"))
            .contains(&package.join("references/verification.md")),
        "operations must route to the authoritative verification workflow"
    );
}

#[test]
fn skill_package_contract_is_complete_and_matches_the_cli_version() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    let cargo: CargoManifest = toml::from_str(&read(root, "Cargo.toml")).unwrap();
    let skill_text = read(root, "skills/qualitygate-cli/SKILL.md");
    let skill: SkillManifest = serde_norway::from_str(frontmatter(&skill_text).unwrap()).unwrap();
    let openai: OpenAiManifest =
        serde_norway::from_str(&read(root, "skills/qualitygate-cli/agents/openai.yaml")).unwrap();
    let package_readme = read(root, "skills/qualitygate-cli/README.md");
    let operations = read(root, "skills/qualitygate-cli/references/operations.md");
    let rule_guide = read(root, "skills/qualitygate-cli/references/builtin-rules.md");
    let authoring = read(root, "skills/qualitygate-cli/references/rule-authoring.md");
    let release = read(root, ".github/workflows/release.yml");
    let package = root.join("skills/qualitygate-cli").canonicalize().unwrap();
    let reachable = reachable_files(&package, "SKILL.md");
    for reference in [
        "verification",
        "operations",
        "rule-authoring",
        "file-contracts",
        "diagnostic-ratchets",
        "junit-evidence",
        "test-inventory",
        "test-effectiveness",
        "agent-feedback",
        "rule-management",
        "selfcheck",
        "runtime-compatibility",
        "runtime-startup",
        "review-pack",
        "design-review",
    ] {
        let path = format!("references/{reference}.md");
        assert!(!read(&root.join("skills/qualitygate-cli"), &path).is_empty());
        assert!(
            reachable.contains(&package.join(&path)),
            "unreachable Skill reference: {path}"
        );
    }

    assert_eq!(skill.name, "qualitygate-cli");
    assert_eq!(skill.metadata.version, cargo.package.version);
    assert!(skill.description.len() <= 1024);
    assert!(!skill.description.contains('\n'));
    let startup = read(root, "skills/qualitygate-cli/references/runtime-startup.md");
    assert!(startup.contains("linux-aarch64"));
    assert!(startup.contains("windows-aarch64"));
    assert!(startup.contains("QUALITYGATE_BUILTIN_RULES_DIR"));
    assert!(startup.contains("Do not build a repository checkout"));
    assert!(!skill_text.contains("TODO"));
    for required in [
        "references/schemas/project-rule.schema.json",
        "references/schemas/language-syntax.schema.json",
        "references/decision-protocol.md",
        "references/examples/design-review-obligations.yaml",
        "references/examples/syntax-reviews.yaml",
    ] {
        assert!(
            reachable.contains(&package.join(required)),
            "unreachable Skill contract: {required}"
        );
    }
    for expected in [
        r#"rules validate "$QUALITYGATE_WORK_REL/candidate.yaml""#,
        "rules generate --input",
        "rules schema --format json",
        "rules source --document AGENTS.md",
        "qualitygate/rules",
        "not constitute that review",
        "acyclic module",
    ] {
        assert!(
            authoring.contains(expected),
            "missing authoring boundary: {expected}"
        );
    }
    let schema: serde_json::Value = serde_json::from_str(&read(
        root,
        "skills/qualitygate-cli/references/schemas/project-rule.schema.json",
    ))
    .unwrap();
    assert_eq!(
        schema,
        qualitygate::config::rule_schema::document().unwrap()
    );
    assert!(openai.policy.allow_implicit_invocation);
    assert_eq!(openai.interface.display_name, "Qualitygate CLI");
    assert!((25..=64).contains(&openai.interface.short_description.len()));
    assert!(
        openai
            .interface
            .default_prompt
            .starts_with("Use $qualitygate-cli")
    );
    for (surface, text) in [
        ("description", &skill.description),
        ("default prompt", &openai.interface.default_prompt),
    ] {
        let text = text.to_ascii_lowercase();
        assert!(
            ["verify", "verification", "check"]
                .iter()
                .any(|topic| text.contains(topic)),
            "{surface} must expose repository verification"
        );
        assert!(
            text.contains("rule"),
            "{surface} must expose rule authoring"
        );
    }
    for expected in [
        "profile: full",
        "scope: delivery",
        "scope: task",
        "plan.pending_delivery_checks",
        "gate.complete: true",
        "gate.decision: pass",
    ] {
        assert!(
            skill_text.contains(expected),
            "missing final code-task gate term: {expected}"
        );
    }
    for expected in [
        "assets/linux-x86_64/qualitygate",
        "assets/linux-aarch64/qualitygate",
        "assets/windows-x86_64/qualitygate.exe",
        "assets/windows-aarch64/qualitygate.exe",
        "references/rules/{core,shared,lang-java,lang-python,lang-typescript,lang-go,lang-c,lang-cpp,lang-rust,lang-shell,lang-yaml}/*.yaml",
        "references/schemas/project-rule.schema.json",
        "references/schemas/language-syntax.schema.json",
        "references/schemas/decision.schema.json",
        "references/schemas/feedback.schema.json",
        "references/schemas/feedback-verification.schema.json",
        "references/schemas/capabilities.schema.json",
        "references/schemas/doctor.schema.json",
        "references/decision-protocol.md",
        "references/verification.md",
        "references/junit-evidence.md",
        "references/runtime-startup.md",
        "references/review-pack.md",
        "references/design-review.md",
        "references/examples/design-review-obligations.yaml",
        "references/examples/syntax-reviews.yaml",
        "references/examples/review-obligations.yaml",
        "references/pilot-evidence.md",
        "assets/pilot/observation-v7.json",
        "assets/pilot/observation-v8.json",
        "assets/pilot/observation-v9.json",
        "assets/pilot/observation-v10.json",
        "ClawHub",
        "workflow_dispatch",
    ] {
        assert!(package_readme.contains(expected), "missing {expected}");
    }
    for expected in [
        "--policy-ref",
        "--trust-store",
        "--evidence-dir",
        "incomplete validation",
    ] {
        assert!(operations.contains(expected), "missing {expected}");
    }
    for expected in [
        "security-sensitive-api",
        "todo-marker",
        "cpp-disabled-test",
        "c-ignored-atomic-cas",
        "workaround-marker",
        "import-boundary",
        "commit-message-convention",
        "test-naming-strict",
        "test-annotation-dependency",
        "no-hardcoded-secrets",
        "no-printf-log",
        "no-unsafe-string",
        "no-test-sleep",
        "no-bare-except",
        "no-os-path",
        "no-print",
        "no-emoji",
        "commit-message-format",
        "python-test-naming",
        "py-no-global-in-function",
        "shell-hardcoded-secret",
        "shell-debug-mode",
        "shell-env-dump",
        "shell-weak-crypto",
        "shell-password-echo",
        "shell-sql-injection",
        "shell-exec-terminates",
        "shell-assignment-spaces",
        "shell-comparison-spaces",
        "shell-line-start-operator",
        "shell-stream-merge-position",
        "shell-trap-uncapturable",
        "shell-trap-numeric-signal",
        "shell-trap-double-quotes",
        "shell-tilde-path",
        "shell-temp-file-hardcoded",
        "shell-missing-shebang",
        "shell-commented-dead-code",
        "rust-extern-without-abi",
        "rust-untrusted-dynamic-library-loading",
        "rust-unsafe-block-in-macro-definition",
        "ts-no-eval",
        "ts-no-debugger",
        "ts-no-alert",
        "ts-no-implied-eval",
        "ts-no-new-function",
        "ts-eqeqeq",
        "ts-no-extend-native",
        "ts-no-prototype-builtins",
        "ts-secure-randomness",
        "ts-no-unsafe-postmessage",
        "ts-no-commented-code",
        "ts-no-personal-info-in-comments",
        "go-sql-injection",
        "go-insecure-randomness",
        "go-tls-insecure-skip-verify",
        "go-hardcoded-credentials",
        "go-ssh-insecure-ignore-host-key",
        "go-file-permission-creation",
        "go-panic-in-exported-function",
        "go-cgo-cstring-without-defer-free",
        "go-relative-import-path",
        "go-dot-import",
        "go-sensitive-info-in-log",
        "go-float-loop-counter",
        "forbidden_imports",
        "rules list --format json",
    ] {
        assert!(rule_guide.contains(expected), "missing {expected}");
    }
    for expected in [
        "qualitygate-cli-skill-",
        "assets/linux-x86_64/qualitygate",
        "assets/linux-aarch64/qualitygate",
        "assets/windows-x86_64/qualitygate.exe",
        "assets/windows-aarch64/qualitygate.exe",
        "aarch64-unknown-linux-gnu",
        "aarch64-pc-windows-msvc",
        "0xAA64",
        "cargo llvm-cov",
        "cargo package --locked",
        "CLAWHUB_TOKEN",
        "clawhub publish skills/qualitygate-cli",
        "references/rules/shared/security-sensitive-api.yaml",
        "references/clippy-ratchet.yaml",
        "references/rust-deprecation.yaml",
        "references/eslint-ratchet.yaml",
        "references/golangci-lint-ratchet.yaml",
        "references/ruff-ratchet.yaml",
        "references/gcc-analyzer-ratchet.yaml",
        "references/clang-static-analyzer-ratchet.yaml",
        "references/checkstyle-ratchet.yaml",
        "references/pmd-ratchet.yaml",
        "references/java-deprecation.yaml",
        "references/java-deprecation-jdk8.yaml",
        "references/java-forbidden-annotations.yaml",
        "references/java-forbidden-annotations.xml",
        "references/deprecation-policies.md",
        "references/rust-deprecation.yaml",
        "references/c-deprecation.yaml",
        "references/cpp-deprecation.yaml",
        "references/go-deprecation.yaml",
        "references/golangci-deprecation.yaml",
        "references/typescript-deprecation.yaml",
        "references/typescript-deprecation-eslint.config.mjs",
        "references/typescript-deprecation-tsconfig.json",
        "references/python-deprecation.yaml",
        "references/python-deprecation-pyrightconfig.json",
        "references/shell-deprecation.yaml",
        "references/spotbugs-ratchet.yaml",
        "skill:references/rules/shared/security-sensitive-api.yaml",
        "references/schemas/project-rule.schema.json",
        "references/schemas/language-syntax.schema.json",
        "references/schemas/decision.schema.json",
        "references/schemas/feedback.schema.json",
        "references/schemas/feedback-verification.schema.json",
        "decision-protocol",
        "junit-evidence",
        "test-inventory",
        "verification",
        "runtime-startup",
        "references/pilot-evidence.md",
        "references/review-pack.md",
        "references/design-review.md",
        "references/examples/design-review-obligations.yaml",
        "references/examples/syntax-reviews.yaml",
        "references/examples/review-obligations.yaml",
        "assets/pilot/observation-v7.json",
        "assets/pilot/observation-v8.json",
        "assets/pilot/observation-v9.json",
        "assets/pilot/observation-v10.json",
        "qualitygate\" rules schema",
    ] {
        assert!(
            release.contains(expected),
            "release workflow missing {expected}"
        );
    }
    for rule in [
        "lang-cpp/cpp-disabled-test",
        "lang-c/c-ignored-atomic-cas",
        "shared/workaround-marker",
        "core/commit-message-convention",
        "shared/test-naming-strict",
        "shared/test-annotation-dependency",
        "shared/no-hardcoded-secrets",
        "shared/no-printf-log",
        "shared/no-unsafe-string",
        "shared/no-test-sleep",
        "shared/no-bare-except",
        "shared/no-os-path",
        "shared/no-print",
        "shared/no-emoji",
        "core/commit-message-format",
        "shared/python-test-naming",
        "lang-shell/shell-hardcoded-secret",
        "lang-shell/shell-debug-mode",
        "lang-shell/shell-env-dump",
        "lang-shell/shell-weak-crypto",
        "lang-shell/shell-password-echo",
        "lang-shell/shell-sql-injection",
        "lang-shell/shell-exec-terminates",
        "lang-shell/shell-assignment-spaces",
        "lang-shell/shell-comparison-spaces",
        "lang-shell/shell-line-start-operator",
        "lang-shell/shell-stream-merge-position",
        "lang-shell/shell-trap-uncapturable",
        "lang-shell/shell-trap-numeric-signal",
        "lang-shell/shell-trap-double-quotes",
        "lang-shell/shell-tilde-path",
        "lang-shell/shell-temp-file-hardcoded",
        "lang-shell/shell-missing-shebang",
        "lang-shell/shell-commented-dead-code",
        "lang-rust/rust-extern-without-abi",
        "lang-rust/rust-untrusted-dynamic-library-loading",
        "lang-rust/rust-unsafe-block-in-macro-definition",
        "lang-typescript/ts-no-eval",
        "lang-typescript/ts-no-debugger",
        "lang-typescript/ts-no-alert",
        "lang-typescript/ts-no-implied-eval",
        "lang-typescript/ts-no-new-function",
        "lang-typescript/ts-eqeqeq",
        "lang-typescript/ts-no-extend-native",
        "lang-typescript/ts-no-prototype-builtins",
        "lang-typescript/ts-secure-randomness",
        "lang-typescript/ts-no-unsafe-postmessage",
        "lang-typescript/ts-no-commented-code",
        "lang-typescript/ts-no-personal-info-in-comments",
        "lang-go/go-sql-injection",
        "lang-go/go-insecure-randomness",
        "lang-go/go-tls-insecure-skip-verify",
        "lang-go/go-hardcoded-credentials",
        "lang-go/go-ssh-insecure-ignore-host-key",
        "lang-go/go-file-permission-creation",
        "lang-go/go-panic-in-exported-function",
        "lang-go/go-cgo-cstring-without-defer-free",
        "lang-go/go-relative-import-path",
        "lang-go/go-dot-import",
        "lang-go/go-sensitive-info-in-log",
        "lang-go/go-float-loop-counter",
        "lang-python/py-eval-exec",
        "lang-python/py-shell-equals-true",
        "lang-python/py-insecure-randomness",
        "lang-python/py-tls-verify-disabled",
        "lang-python/py-yaml-unsafe-load",
        "lang-python/py-sql-string-format",
        "lang-python/py-hardcoded-credentials",
        "lang-python/py-tempfile-mktemp",
        "lang-python/py-bare-except",
        "lang-python/py-no-global-in-function",
        "lang-python/py-mutable-default-argument",
        "lang-python/py-assert-in-production",
        "lang-python/py-sensitive-info-in-log",
        "lang-python/py-pickle-load",
        "lang-python/py-jsonpickle",
        "lang-c/c-array-safety",
        "lang-c/c-assertion-discipline",
        "lang-c/c-control-flow",
        "lang-c/c-expression-safety",
        "lang-c/c-file-security",
        "lang-c/c-function-safety",
        "lang-c/c-numeric-literal",
        "lang-cpp/cpp-no-realloc",
        "lang-cpp/cpp-no-alloca",
        "lang-cpp/cpp-no-unsafe-memfunc",
        "lang-cpp/cpp-throw-by-value",
        "lang-cpp/cpp-catch-by-reference",
        "lang-cpp/cpp-no-direct-mutex",
        "lang-cpp/cpp-no-std-move-local-return",
        "lang-cpp/cpp-no-unsafe-rand",
        "lang-cpp/cpp-no-throw-spec",
        "lang-cpp/cpp-no-reinterpret-cast",
        "lang-cpp/cpp-no-const-cast",
        "lang-cpp/cpp-no-delete-this",
        "lang-cpp/cpp-prefer-make-smart-pointer",
        "lang-cpp/cpp-use-nullptr",
        "lang-cpp/cpp-no-macro-constant",
        "lang-cpp/cpp-no-using-namespace-in-header",
        "lang-c/c-no-atoi",
        "lang-c/c-no-goto",
        "lang-c/c-no-process-launch",
        "lang-python/py-none-comparison",
        "lang-python/py-walrus-operator",
        "lang-python/py-lambda-assignment",
        "lang-go/go-unsafe-package",
        "lang-go/go-os-exit",
        "lang-go/go-import-alias",
        "lang-shell/shell-eval",
        "lang-shell/shell-alias",
        "lang-shell/shell-chmod-read",
        "lang-typescript/ts-no-with",
        "lang-typescript/ts-no-var",
        "lang-typescript/ts-no-arguments",
        "lang-java/java-thread-stop",
        "lang-java/java-thread-yield",
        "lang-java/java-manual-gc",
        "lang-java/java-finalizer",
        "lang-java/java-implicit-charset",
        "lang-java/java-implicit-locale",
        "lang-java/java-insecure-random",
        "lang-java/java-weak-crypto",
        "lang-java/java-empty-catch",
        "lang-java/java-finally-exit",
        "lang-java/java-sql-concat",
        "lang-java/java-runtime-exec",
    ] {
        assert!(release.contains(rule), "release workflow missing {rule}");
        assert!(
            root.join(format!(
                "skills/qualitygate-cli/references/rules/{rule}.yaml"
            ))
            .is_file()
        );
    }
}

#[test]
fn published_skill_has_only_bundled_document_references_and_template() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    let skill = root.join("skills/qualitygate-cli").canonicalize().unwrap();
    let bundled = read(&skill, "assets/pilot/observation-v7.json");
    assert_eq!(bundled, read(root, "templates/pilot/observation-v7.json"));
    let template: serde_json::Value = serde_json::from_str(&bundled).unwrap();
    assert_eq!(template["schema_version"], 7);
    let bundled_v8 = read(&skill, "assets/pilot/observation-v8.json");
    assert_eq!(
        bundled_v8,
        read(root, "templates/pilot/observation-v8.json")
    );
    let template_v8: serde_json::Value = serde_json::from_str(&bundled_v8).unwrap();
    assert_eq!(template_v8["schema_version"], 8);
    let bundled_v9 = read(&skill, "assets/pilot/observation-v9.json");
    assert_eq!(
        bundled_v9,
        read(root, "templates/pilot/observation-v9.json")
    );
    let template_v9: serde_json::Value = serde_json::from_str(&bundled_v9).unwrap();
    assert_eq!(template_v9["schema_version"], 9);
    let bundled_v10 = read(&skill, "assets/pilot/observation-v10.json");
    assert_eq!(
        bundled_v10,
        read(root, "templates/pilot/observation-v10.json")
    );
    let template_v10: serde_json::Value = serde_json::from_str(&bundled_v10).unwrap();
    assert_eq!(template_v10["schema_version"], 10);
    assert!(template_v10["protocol"]["budget"].is_null());
    assert!(
        template_v10["protocol"]["thresholds"]
            .get("cost_ratio_max")
            .is_none()
    );

    for file in super::files(&skill) {
        if file.extension().is_none_or(|extension| extension != "md") {
            continue;
        }
        let markdown = std::fs::read_to_string(&file).unwrap();
        for unavailable in ["docs/pilot-phase-", "templates/pilot/", "../../.github/"] {
            assert!(
                !markdown.contains(unavailable),
                "{} references an unpackaged repository path: {unavailable}",
                file.display()
            );
        }
        for event in Parser::new(&markdown) {
            if let Event::Start(Tag::Link { dest_url, .. } | Tag::Image { dest_url, .. }) = event {
                let destination = dest_url.split('#').next().unwrap();
                if destination.is_empty() {
                    continue;
                }
                assert!(
                    !destination.contains("://"),
                    "{} links outside the Skill package: {destination}",
                    file.display()
                );
                let resolved = file
                    .parent()
                    .unwrap()
                    .join(destination)
                    .canonicalize()
                    .unwrap();
                assert!(
                    resolved.starts_with(&skill) && resolved.is_file(),
                    "{} links outside the Skill package: {destination}",
                    file.display()
                );
            }
        }
    }
}

#[test]
fn skill_capability_examples_match_runtime_validation() {
    fn example(name: &str) -> serde_json::Value {
        let root = Path::new(env!("CARGO_MANIFEST_DIR"));
        let text = read(
            root,
            &format!("skills/qualitygate-cli/references/{name}.md"),
        );
        let mut examples = Vec::new();
        let mut yaml = None;
        for event in Parser::new(&text) {
            match event {
                Event::Start(Tag::CodeBlock(CodeBlockKind::Fenced(kind)))
                    if kind.as_ref() == "yaml" =>
                {
                    yaml = Some(String::new());
                }
                Event::Text(text) if yaml.is_some() => yaml.as_mut().unwrap().push_str(&text),
                Event::End(TagEnd::CodeBlock) => {
                    if let Some(text) = yaml.take() {
                        examples.push(text);
                    }
                }
                _ => {}
            }
        }
        assert_eq!(
            examples.len(),
            1,
            "expected one complete YAML example in {name}"
        );
        serde_norway::from_str(&examples[0]).unwrap()
    }

    let mut rule = example("file-contracts");
    rule["source"]["content_hash"] = qualitygate::snapshot::digest(b"fixture policy").into();
    assert!(qualitygate::config::rule_schema::parse(&serde_json::to_vec(&rule).unwrap()).is_ok());
    rule["when"]["change"] = "any".into();
    assert!(qualitygate::config::rule_schema::parse(&serde_json::to_vec(&rule).unwrap()).is_err());

    let mut config = example("diagnostic-ratchets");
    assert!(qualitygate::config::parse(&serde_json::to_vec(&config).unwrap()).is_ok());
    config["checks"][0]["reports"][0]
        .as_object_mut()
        .unwrap()
        .remove("baseline");
    assert!(qualitygate::config::parse(&serde_json::to_vec(&config).unwrap()).is_err());

    let mut paired =
        serde_json::json!({"schema_version":1,"checks":[example("test-effectiveness")]});
    let policy = qualitygate::config::parse(&serde_json::to_vec(&paired).unwrap()).unwrap();
    let plan = qualitygate::config::Plan::build(&policy, None, "full").unwrap();
    let spec = plan.commands[0].test_effectiveness.as_ref().unwrap();
    assert_eq!(spec.required_counterexamples.len(), 1);
    assert_eq!(spec.required_counterexamples[0].name, "duplicate");
    paired["checks"][0]["test_effectiveness"]["required_counterexamples"][0]["file"] =
        "src/orders.rs".into();
    assert!(qualitygate::config::parse(&serde_json::to_vec(&paired).unwrap()).is_err());

    let mut inventory = example("test-inventory");
    let policy = qualitygate::config::parse(&serde_json::to_vec(&inventory).unwrap()).unwrap();
    let plan = qualitygate::config::Plan::build(&policy, None, "full").unwrap();
    let spec = &plan.commands[0].reports[0];
    assert_eq!(
        spec.format,
        qualitygate::config::ReportFormat::TestInventory
    );
    assert_eq!(spec.inventory.as_ref().unwrap().minimum_instances, Some(5));
    inventory["checks"][0]["reports"][0]["inventory"]["runner"] = "google_test".into();
    assert!(qualitygate::config::parse(&serde_json::to_vec(&inventory).unwrap()).is_err());

    let value = example("junit-evidence");
    let task = qualitygate::config::parse_task(&serde_json::to_vec(&value).unwrap()).unwrap();
    let policy = qualitygate::config::parse(b"schema_version: 1\n").unwrap();
    let plan = qualitygate::config::Plan::build(&policy, Some(&task), "full").unwrap();
    let id = &plan.acceptance["duplicate-request"];
    let check = plan.commands.iter().find(|check| &check.id == id).unwrap();
    assert!(check.required && plan.required.contains(id));
    assert_eq!(check.findings_exit_codes, [1]);
    let spec = &check.reports[0];
    assert_eq!(spec.maximum_flaky_tests, Some(0));
    assert_eq!(spec.minimum_tests, Some(1));
    assert_eq!(spec.expected_cases.len(), 1);
    for (name, outcome, blocked) in [
        ("test_duplicate_request", "passed", false),
        ("test_unrelated_request", "missing", true),
    ] {
        let xml = format!(
            "<testsuite tests='1'><testcase classname='tests.test_orders' name='{name}'/></testsuite>"
        );
        let (_, matched) = qualitygate::adapters::reports::parse_with_expected_cases(
            spec.format,
            xml.as_bytes(),
            &spec.expected_cases,
        )
        .unwrap();
        let (evidence, gap) = matched.evidence(&spec.path);
        assert_eq!(evidence[0]["outcome"], outcome);
        assert_eq!(gap.is_some(), blocked);
    }
}

#[test]
fn executable_catalog_reads_skill_reference_rules_without_compiled_manifests() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    for expected in [
        "core/line-ending.yaml",
        "shared/security-sensitive-api.yaml",
        "shared/todo-marker.yaml",
        "shared/workaround-marker.yaml",
        "lang-cpp/cpp-disabled-test.yaml",
        "lang-c/c-ignored-atomic-cas.yaml",
        "shared/import-boundary.yaml",
        "shared/dependency-graph.yaml",
        "lang-java/module-boundary.yaml",
        "lang-python/pytest-naming.yaml",
        "lang-c/c-array-safety.yaml",
        "lang-cpp/cpp-no-realloc.yaml",
        "lang-java/java-thread-stop.yaml",
    ] {
        assert!(
            root.join("skills/qualitygate-cli/references/rules")
                .join(expected)
                .is_file(),
            "missing Skill rule asset: {expected}"
        );
    }
    assert!(!root.join("skills/qualitygate-cli/rules").exists());
    let config = qualitygate::config::Config {
        rulesets: qualitygate::config::RULESETS
            .iter()
            .map(|package| (*package).into())
            .collect(),
        ..qualitygate::config::Config::default()
    };
    let catalog = qualitygate::config::catalog::Catalog::load(&config, std::iter::empty()).unwrap();
    assert!(catalog.entries.len() >= 14);
    assert!(catalog.entries.values().all(|entry| {
        entry.builtin.is_some() && entry.origin.starts_with("skill:references/rules/")
    }));
    let release = read(root, ".github/workflows/release.yml");
    let rules = release
        .split_once("required_rules=(")
        .and_then(|(_, rest)| rest.split_once(')'))
        .expect("release rule inventory")
        .0;
    let mut required = BTreeSet::new();
    for path in rules.split_whitespace() {
        assert!(
            required.insert(path.to_owned()),
            "duplicate release rule: {path}"
        );
    }
    let packaged = catalog
        .entries
        .iter()
        .map(|(id, entry)| {
            let path = format!("{}/{id}", entry.package);
            assert_eq!(entry.origin, format!("skill:references/rules/{path}.yaml"));
            path
        })
        .collect::<BTreeSet<_>>();
    assert_eq!(required, packaged, "release rules differ from the catalog");
    let catalog = read(root, "src/qualitygate/rule_catalog/catalog.rs");
    let environment = read(root, "src/qualitygate/env.rs");
    assert!(!catalog.contains("include_str!(\"../../../qualitygate/rules/"));
    assert!(environment.contains("BUILTIN_RULES_DIR_ENV"));
}

#[path = "skill_operations.rs"]
mod operations;

#[test]
fn runtime_preflight_package_preserves_compatibility_and_delivery_boundaries() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    let skill = read(root, "skills/qualitygate-cli/SKILL.md");
    let startup = read(root, "skills/qualitygate-cli/references/runtime-startup.md");
    let runtime_guidance = format!("{skill}\n{startup}");
    let reference = read(
        root,
        "skills/qualitygate-cli/references/runtime-compatibility.md",
    );
    for text in [
        "runtime compatibility",
        "cygpath -m",
        "MSYS2_ARG_CONV_EXCL",
        "MINGW*|MSYS*",
        "Linux and WSL",
        "capabilities",
    ] {
        assert!(
            runtime_guidance.contains(text),
            "missing Skill runtime contract: {text}"
        );
    }
    for text in [
        "v0.5.5",
        "98c0a66",
        "v0.5.7",
        "82f51a8",
        "--snapshot-max-file-mib",
        "120-second",
        "--probe-tools",
        "not delivery acceptance",
        "config.unknown_field",
        "schemas/doctor.schema.json",
    ] {
        assert!(
            reference.contains(text),
            "missing runtime reference contract: {text}"
        );
    }
    let ci = read(root, ".github/workflows/pr-checks.yml");
    // The complete integration selector includes the doctor target in both gates.
    assert!(ci.contains("--test '*'"));
    assert!(ci.contains("Native PowerShell preflight"));
    assert!(ci.contains("Native Git Bash preflight"));
    assert!(read(root, "qualitygate.yaml").contains("--test, \"*\""));
    for (name, schema) in [
        (
            "capabilities",
            qualitygate::config::preflight_schema::capabilities_document().unwrap(),
        ),
        (
            "doctor",
            qualitygate::config::preflight_schema::doctor_document().unwrap(),
        ),
        (
            "feedback-verification",
            qualitygate::config::decision_schema::feedback_verification_document().unwrap(),
        ),
    ] {
        let bundled: serde_json::Value = serde_json::from_str(&read(
            root,
            &format!("skills/qualitygate-cli/references/schemas/{name}.schema.json"),
        ))
        .unwrap();
        assert_eq!(schema, bundled);
    }
}
