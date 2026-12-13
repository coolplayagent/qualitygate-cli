use globset::Glob;
use serde_norway::Value;
use std::{path::Path, time::Duration};

#[tokio::test]
async fn documentation_repository_integration_gate_covers_cargo_targets() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    let text = std::fs::read_to_string(root.join("qualitygate.yaml")).unwrap();
    let policy: serde_norway::Value = serde_norway::from_str(&text).unwrap();
    let integration = policy["checks"]
        .as_sequence()
        .unwrap()
        .iter()
        .find(|check| check["id"] == "integration")
        .unwrap();
    let argv: Vec<_> = integration["argv"]
        .as_sequence()
        .unwrap()
        .iter()
        .map(|arg| arg.as_str().unwrap())
        .collect();
    assert_eq!(&argv[..2], ["cargo", "test"]);
    assert!(argv.contains(&"--locked") && argv.contains(&"--all-features"));
    let mut patterns = Vec::new();
    let mut args = argv[2..].iter();
    while let Some(arg) = args.next() {
        match *arg {
            "--locked" | "--all-features" | "--no-fail-fast" => {}
            "--test" => patterns.push(Glob::new(args.next().unwrap()).unwrap().compile_matcher()),
            other => {
                panic!("Integration gate must not filter tests or select unit targets: {other}")
            }
        }
    }
    assert!(!patterns.is_empty());

    // Ask Cargo for its actual target inventory; do not duplicate target discovery
    // or recursively compile tests while the parent Cargo process is running.
    let output = qualitygate::runner::capture(
        &[
            env!("CARGO").into(),
            "metadata".into(),
            "--no-deps".into(),
            "--locked".into(),
            "--offline".into(),
            "--format-version".into(),
            "1".into(),
        ],
        root,
        None,
        Duration::from_secs(30),
    )
    .await
    .unwrap();
    assert!(!output.timed_out, "Cargo metadata timed out");
    assert_eq!(output.capture_error, None);
    assert_eq!(
        output.exit_code,
        Some(0),
        "Cargo metadata failed: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    let metadata: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
    let package = metadata["packages"]
        .as_array()
        .unwrap()
        .iter()
        .find(|package| package["name"] == env!("CARGO_PKG_NAME"))
        .unwrap();
    let targets: Vec<_> = package["targets"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|target| target["kind"] == serde_json::json!(["test"]))
        .map(|target| target["name"].as_str().unwrap())
        .collect();
    assert!(!targets.is_empty());
    let missing: Vec<_> = targets
        .iter()
        .filter(|target| !patterns.iter().any(|pattern| pattern.is_match(target)))
        .collect();
    assert!(
        missing.is_empty(),
        "Unselected integration targets: {missing:?}"
    );
    check_native_partition(&targets);

    // Older CLI versions classify any standalone "test" argument as a
    // request for Cargo test evidence, even after the "run" subcommand.
    let selfcheck = policy["checks"]
        .as_sequence()
        .unwrap()
        .iter()
        .find(|check| check["id"] == "selfcheck")
        .unwrap();
    let args = selfcheck["argv"].as_sequence().unwrap();
    assert!(args.iter().any(|arg| arg == "--profile=test"));
    assert!(!args.iter().any(|arg| arg == "test"));
}

fn workflow(file: &str) -> Value {
    let path = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join(".github/workflows")
        .join(file);
    serde_norway::from_str(&std::fs::read_to_string(path).unwrap()).unwrap()
}

fn check_native_partition(targets: &[&str]) {
    let ci = workflow("pr-checks.yml");
    let job = &ci["jobs"]["cross-platform"];
    let matrix = &job["strategy"]["matrix"];
    assert_eq!(job["timeout-minutes"].as_u64(), Some(30));
    assert_eq!(job["strategy"]["fail-fast"].as_bool(), Some(false));
    let platforms = matrix["os"].as_sequence().unwrap();
    for os in ["windows-latest", "macos-latest"] {
        assert!(platforms.iter().any(|value| value == os), "{os}");
    }
    let mut core = 0;
    let mut groups = Vec::new();
    for suite in matrix["suite"].as_sequence().unwrap() {
        let args = suite["targets"].as_str().unwrap();
        if args == "--lib --bins --examples --benches" {
            core += 1;
            continue;
        }
        let pattern = args
            .strip_prefix("--test '")
            .and_then(|arg| arg.strip_suffix('\''))
            .expect("Expected one quoted Cargo integration target glob");
        let group = Glob::new(pattern).unwrap().compile_matcher();
        assert!(targets.iter().any(|t| group.is_match(t)), "Empty {args}");
        groups.push(group);
    }
    assert_eq!(core, 1);
    for name in targets
        .iter()
        .copied()
        .chain(["NewTarget", "_future", "z_future"])
    {
        let count = groups.iter().filter(|group| group.is_match(name)).count();
        assert_eq!(count, 1, "{name} must run in exactly one native suite");
    }
    let steps = job["steps"].as_sequence().unwrap();
    for condition in ["runner.os == 'Windows'", "runner.os != 'Windows'"] {
        assert!(steps.iter().any(|step| {
            step["if"] == condition
                && step["run"] == "cargo test --locked --all-features ${{ matrix.suite.targets }}"
        }));
    }
}

#[test]
fn slow_pr_gates_queue_immediately_and_format_failure_keeps_short_checks_runnable() {
    let ci = workflow("pr-checks.yml");
    let jobs = &ci["jobs"];
    for name in ["miri", "coverage", "cross-platform", "address-sanitizer"] {
        assert!(
            jobs[name].is_mapping() && jobs[name]["needs"].is_null(),
            "{name}"
        );
    }
    let ready = "github.event_name != 'pull_request' || github.event.pull_request.draft == false";
    for (name, command) in [
        ("format", "cargo fmt --all -- --check"),
        (
            "rust-integration",
            "cargo test --locked --no-fail-fast --test '*' --all-features",
        ),
    ] {
        let job = &jobs[name];
        assert!(job["needs"].is_null());
        assert_eq!(job["if"], ready);
        let steps = job["steps"].as_sequence().unwrap();
        for required in [command, "git diff --exit-code"] {
            assert!(steps.iter().any(|step| step["run"] == required), "{name}");
        }
    }
    assert_eq!(jobs["stable"]["needs"], "format");
    for (name, job) in jobs.as_mapping().unwrap() {
        if job["needs"] == "format" {
            let condition = job["if"].as_str().unwrap();
            assert!(condition.contains("!cancelled()"), "{name:?}");
            assert!(!condition.contains("success()"), "{name:?}");
        }
    }
}

#[test]
fn release_builds_wait_for_every_parallel_gate_and_only_pushes_publish() {
    let release = workflow("release.yml");
    let jobs = &release["jobs"];
    let build_inputs = jobs["build"]["needs"].as_sequence().unwrap();
    for (name, commands) in [
        (
            "quality",
            &[
                "cargo check --locked",
                "cargo clippy --locked",
                "cargo package --locked",
                "skill_package_contract_is_complete_and_matches_the_cli_version",
            ][..],
        ),
        (
            "tests",
            &["cargo test --locked --all-targets --all-features"][..],
        ),
        (
            "coverage",
            &["cargo llvm-cov --locked --all-targets --all-features --fail-under-lines 90"][..],
        ),
    ] {
        let job = &jobs[name];
        assert_eq!(job["needs"], "verify");
        assert!(build_inputs.iter().any(|input| input == name), "{name}");
        let steps = job["steps"].as_sequence().unwrap();
        for command in commands.iter().copied().chain(["git diff --exit-code"]) {
            assert!(
                steps.iter().any(|step| {
                    step["run"]
                        .as_str()
                        .is_some_and(|run| run.contains(command))
                        && step["continue-on-error"].is_null()
                }),
                "{name} must enforce {command}"
            );
        }
    }
    for (name, dependency) in [
        ("skill", "build"),
        ("release", "skill"),
        ("publish-skill", "release"),
    ] {
        let inputs = jobs[name]["needs"].as_sequence().unwrap();
        assert!(inputs.iter().any(|input| input == dependency));
        if name != "skill" {
            assert_eq!(jobs[name]["if"], "github.event_name == 'push'");
        }
    }
}
