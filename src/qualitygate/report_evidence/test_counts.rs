//! Verifies recognized test commands when no structured test report is configured.

use crate::{
    config::{CommandCheck, ReportFormat},
    runner::Output,
};
use anyhow::{Context, Result, bail};
use std::{
    path::Path,
    sync::{Arc, LazyLock},
};

#[derive(Clone, Copy)]
enum Source {
    None,
    Cargo,
    MissingReport,
}

#[derive(Debug, Default, serde::Serialize)]
pub(crate) struct CargoCounts {
    pub executed: usize,
    pub failures: usize,
    skipped: usize,
    measured: usize,
    filtered_out: usize,
    suites: usize,
}

// Compile once. Inspect each declared result, including malformed neighbors
// of a valid suite, instead of searching only for successful regex matches.
static SUMMARY: LazyLock<regex::Regex> = LazyLock::new(|| {
    regex::Regex::new(
        r"^test result: (ok|FAILED)\. ([0-9]+) passed; ([0-9]+) failed; ([0-9]+) ignored; ([0-9]+) measured; ([0-9]+) filtered out; finished in [0-9]+(?:\.[0-9]+)?s$",
    ).expect("static libtest summary grammar")
});

impl CargoCounts {
    fn parse(text: &str) -> Result<Self> {
        let mut totals = Self::default();
        let add = |a: usize, b| a.checked_add(b).context("Test count overflow");
        for line in text.lines().filter(|line| line.starts_with("test result:")) {
            let suite = totals.suites + 1;
            let row = SUMMARY
                .captures(line)
                .with_context(|| format!("Malformed or incomplete Cargo test summary {suite}"))?;
            let failures: usize = row[3].parse()?;
            if (&row[1] == "FAILED") != (failures != 0) {
                bail!("Cargo test summary {suite} contradicts its failure count");
            }
            totals.executed = add(add(totals.executed, row[2].parse()?)?, failures)?;
            totals.failures = add(totals.failures, failures)?;
            totals.skipped = add(totals.skipped, row[4].parse()?)?;
            totals.measured = add(totals.measured, row[5].parse()?)?;
            totals.filtered_out = add(totals.filtered_out, row[6].parse()?)?;
            totals.suites = suite;
        }
        if totals.suites == 0 {
            bail!(
                "Cargo test did not produce usable test counts; supply a structured test report for a custom runner"
            );
        }
        Ok(totals)
    }
}

/// Keep captured evidence available even if the parsing worker fails. The
/// worker borrows the original buffers through a shared owner, never a copy.
pub(crate) async fn from_capture(
    check: &CommandCheck,
    output: Output,
) -> (Arc<Output>, Result<Option<CargoCounts>>) {
    let source = source(check);
    let output = Arc::new(output);
    let counts = if matches!(source, Source::Cargo) {
        let captured = Arc::clone(&output);
        tokio::task::spawn_blocking(move || count(source, &captured.stdout))
            .await
            .context("Test-count parsing worker did not complete")
            .and_then(|result| result)
    } else {
        count(source, &output.stdout)
    };
    (output, counts)
}

fn python_version(suffix: &str) -> bool {
    let mut components = suffix.split('.');
    matches!(components.next(), Some("2" | "3"))
        && components.next().is_none_or(|minor| {
            !minor.is_empty() && minor.bytes().all(|digit| digit.is_ascii_digit())
        })
        && components.next().is_none()
}

// Follow the interpreter's option boundary only. Script arguments, -c source,
// shell strings and other modules are opaque to this recognizer.
fn pytest_module(program: &str, args: &[String]) -> bool {
    let program = program.strip_suffix(".exe").unwrap_or(program);
    if program != "py"
        && !program
            .strip_prefix("python")
            .is_some_and(|suffix| suffix.is_empty() || python_version(suffix))
    {
        return false;
    }
    let mut args = args.iter().map(String::as_str);
    while let Some(arg) = args.next() {
        let Some(options) = arg.strip_prefix('-').filter(|s| !s.is_empty()) else {
            return false;
        };
        if program == "py" && python_version(options) {
            continue;
        }
        if options == "-check-hash-based-pycs" {
            args.next();
            continue;
        }
        for (index, option) in options.bytes().enumerate() {
            match option {
                b'm' => {
                    let suffix = &options[index + 1..];
                    let module = if suffix.is_empty() {
                        args.next().unwrap_or_default()
                    } else {
                        suffix
                    };
                    return matches!(module, "pytest" | "pytest.__main__");
                }
                b'W' | b'X' => {
                    if index + 1 == options.len() {
                        args.next();
                    }
                    break;
                }
                flag if b"bBdEiIOPqRsSuvx".contains(&flag) => {}
                _ => return false,
            }
        }
    }
    false
}

// Only the selected subcommand is meaningful. In particular, "test" may be a
// binary, a config path or an argument to a program launched by cargo run.
fn cargo_test(args: &[String]) -> bool {
    let mut args = args.iter().map(String::as_str).peekable();
    args.next_if(|arg| arg.starts_with('+'));
    while let Some(arg) = args.next() {
        match arg {
            "test" | "t" => return true,
            "--config" | "--color" | "-C" | "-Z" => {
                args.next();
            }
            "--version" | "-V" | "--help" | "-h" | "--list" | "--explain" => return false,
            _ if arg.starts_with('-') => {}
            _ => return false,
        }
    }
    false
}

fn go_test(args: &[String]) -> bool {
    let mut args = args.iter().map(String::as_str);
    let command = match args.next() {
        Some("-C") => args.nth(1),
        Some(arg) if arg.starts_with("-C=") => args.next(),
        other => other,
    };
    command == Some("test")
}

fn gradle_test(args: &[String]) -> bool {
    let mut args = args.iter().map(String::as_str);
    while let Some(arg) = args.next() {
        match arg {
            "-x"
            | "--exclude-task"
            | "-p"
            | "--project-dir"
            | "-g"
            | "--gradle-user-home"
            | "-I"
            | "--init-script"
            | "--include-build"
            | "--project-cache-dir"
            | "--group" => {
                args.next();
            }
            _ if arg.starts_with('-') => {}
            _ if matches!(arg.rsplit(':').next(), Some("test" | "verify")) => return true,
            _ => {}
        }
    }
    false
}

fn node_test(args: &[String]) -> bool {
    let mut args = args.iter().map(String::as_str);
    while let Some(arg) = args.next() {
        match arg {
            "--test" => return true,
            "-r"
            | "--require"
            | "--import"
            | "--loader"
            | "--experimental-loader"
            | "--test-reporter"
            | "--test-reporter-destination"
            | "--test-name-pattern"
            | "--test-skip-pattern"
            | "--conditions"
            | "-C" => {
                args.next();
            }
            "--" | "-" | "--help" | "--version" | "--eval" | "--print" => return false,
            _ if arg.starts_with("-e") || arg.starts_with("-p") => return false,
            _ if arg.starts_with('-') => {}
            _ => return false,
        }
    }
    false
}

// Cover the package-manager forms emitted by project discovery without
// executing or interpreting the project's script, shell or manifest.
fn package_test(manager: &str, args: &[String]) -> bool {
    let mut args = args.iter().map(String::as_str);
    let mut run = false;
    while let Some(arg) = args.next() {
        match arg {
            "test" => return true,
            "t" | "tst" if !run && manager == "npm" => return true,
            "run" if !run => run = true,
            "run-script" | "rum" | "urn" if !run && manager == "npm" => run = true,
            "-w" if manager == "pnpm" => {}
            "-C" | "--dir" | "--cwd" | "--prefix" | "-w" | "--workspace" | "--filter" | "-F"
            | "--userconfig" | "--cache" | "--registry" | "--loglevel" => {
                args.next();
            }
            "--help" | "--version" => return false,
            _ if arg.starts_with('-') => {}
            _ => return false,
        }
    }
    false
}

fn maven_test(args: &[String]) -> bool {
    let mut args = args.iter().map(String::as_str);
    while let Some(arg) = args.next() {
        match arg {
            // Only a separate option value consumes the next token. Attached
            // forms such as -Pci and --projects=app leave the next goal intact.
            "-pl"
            | "--projects"
            | "-P"
            | "--activate-profiles"
            | "-rf"
            | "--resume-from"
            | "-f"
            | "--file"
            | "-s"
            | "--settings"
            | "-gs"
            | "--global-settings"
            | "-t"
            | "--toolchains"
            | "-gt"
            | "--global-toolchains"
            | "-l"
            | "--log-file"
            | "-D"
            | "--define"
            | "-b"
            | "--builder"
            | "-T"
            | "--threads"
            | "--color"
            | "-emp"
            | "--encrypt-master-password"
            | "-ep"
            | "--encrypt-password" => {
                args.next();
            }
            "test"
            | "verify"
            | "surefire:test"
            | "failsafe:integration-test"
            | "failsafe:verify" => return true,
            _ if arg.starts_with("org.apache.maven.plugins:maven-surefire-plugin:")
                && arg.ends_with(":test") =>
            {
                return true;
            }
            _ if arg.starts_with("org.apache.maven.plugins:maven-failsafe-plugin:")
                && (arg.ends_with(":integration-test") || arg.ends_with(":verify")) =>
            {
                return true;
            }
            _ => {}
        }
    }
    false
}

fn source(check: &CommandCheck) -> Source {
    if check
        .reports
        .iter()
        .any(|report| report.format == ReportFormat::Junit || report.minimum_tests.is_some())
    {
        return Source::None;
    }
    let Some((program, args)) = check.argv.split_first() else {
        return Source::None;
    };
    let path = Path::new(program);
    let name = path
        .file_name()
        .and_then(|file| file.to_str())
        .unwrap_or("");
    #[cfg(windows)]
    let lower = name.to_ascii_lowercase();
    #[cfg(windows)]
    let name = lower.as_str();
    if matches!(name, "py.test" | "py.test.exe") || pytest_module(name, args) {
        return Source::MissingReport;
    }
    let executable = Path::new(name)
        .file_stem()
        .and_then(|name| name.to_str())
        .unwrap_or("");
    match executable {
        "cargo" if cargo_test(args) => Source::Cargo,
        "pytest" => Source::MissingReport,
        "mvn" | "mvnw" if maven_test(args) => Source::MissingReport,
        "gradle" | "gradlew" if gradle_test(args) => Source::MissingReport,
        "go" if go_test(args) => Source::MissingReport,
        "node" if node_test(args) => Source::MissingReport,
        "npm" | "pnpm" | "yarn" | "bun" if package_test(executable, args) => Source::MissingReport,
        _ => Source::None,
    }
}

fn count(source: Source, bytes: &[u8]) -> Result<Option<CargoCounts>> {
    match source {
        Source::None => Ok(None),
        Source::MissingReport => {
            bail!("Test commands require a configured test-count report (for example JUnit)")
        }
        Source::Cargo => Ok(Some(CargoCounts::parse(std::str::from_utf8(bytes)?)?)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn command(argv: &str) -> CommandCheck {
        serde_norway::from_str(&format!("id: tests\nargv: {argv}\n")).unwrap()
    }

    fn from_output(check: &CommandCheck, bytes: &[u8]) -> Result<Option<usize>> {
        Ok(count(source(check), bytes)?.map(|tests| tests.executed))
    }

    #[tokio::test(flavor = "current_thread")]
    async fn counting_keeps_captured_buffers_and_metadata_when_parsing_fails() {
        for (argv, stdout, expected) in [
            (
                "[cargo, test]",
                "test result: FAILED. 2 passed; 1 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.01s\n",
                Some(Some(3)),
            ),
            ("[cargo, test]", "truncated test output", None),
            ("[cargo, build]", "build output", Some(None)),
            ("[pytest]", "test output without a report", None),
        ] {
            let captured = Output {
                stdout: stdout.as_bytes().to_vec(),
                stderr: b"captured stderr".to_vec(),
                exit_code: Some(101),
                started_at_ms: 100,
                ended_at_ms: 120,
                duration_ms: 20,
                timed_out: true,
                capture_error: Some("capture failure".into()),
            };
            let stdout_address = captured.stdout.as_ptr() as usize;
            let stderr_address = captured.stderr.as_ptr() as usize;
            let (captured, counts) = from_capture(&command(argv), captured).await;
            assert_eq!(
                counts
                    .ok()
                    .map(|summary| summary.map(|tests| tests.executed)),
                expected,
                "{argv}"
            );
            assert_eq!(captured.stdout.as_ptr() as usize, stdout_address);
            assert_eq!(captured.stderr.as_ptr() as usize, stderr_address);
            assert_eq!(captured.stdout, stdout.as_bytes());
            assert_eq!(captured.stderr, b"captured stderr");
            assert_eq!(captured.exit_code, Some(101));
            assert_eq!(
                (
                    captured.started_at_ms,
                    captured.ended_at_ms,
                    captured.duration_ms
                ),
                (100, 120, 20)
            );
            assert!(captured.timed_out);
            assert_eq!(captured.capture_error.as_deref(), Some("capture failure"));
            assert_eq!(Arc::strong_count(&captured), 1);
        }
    }

    #[test]
    fn rust_summaries_count_all_executed_suites_and_exclude_skips() {
        let check = command("[cargo, test]");
        let output = b"test result: ok. 2 passed; 0 failed; 9 ignored; 0 measured; 0 filtered out; finished in 0.01s\n\ntest result: FAILED. 1 passed; 1 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.02s\n";
        assert_eq!(from_output(&check, output).unwrap(), Some(4));
        assert_eq!(from_output(&check, b"test result: ok. 0 passed; 0 failed; 3 ignored; 0 measured; 0 filtered out; finished in 0.00s\n").unwrap(), Some(0));
        assert!(from_output(&check, b"compiled, no tests run").is_err());
        assert!(from_output(&check, b"warning: test result: ok. 10 passed; 0 failed;\n").is_err());
        assert!(from_output(&check, b"test result: ok. 18446744073709551615 passed; 1 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.00s\n").is_err());
    }

    #[test]
    fn every_cargo_suite_must_be_consistent_and_complete() {
        let success = "test result: ok. 2 passed; 0 failed; 1 ignored; 2 measured; 3 filtered out; finished in 1s";
        let failed = "test result: FAILED. 1 passed; 1 failed; 0 ignored; 1 measured; 1 filtered out; finished in 0.02s";
        let tests = CargoCounts::parse(&format!("{failed}\r\n\r\n{success}\r\n")).unwrap();
        assert_eq!(
            serde_json::to_value(tests).unwrap(),
            serde_json::json!({"executed":4,"failures":1,"skipped":1,"measured":3,"filtered_out":4,"suites":2})
        );
        for bad in [
            success.replace("ok.", "FAILED."),
            failed.replace("FAILED.", "ok."),
            success.replace("1s", "1xs"),
            success.replace("1s", "1s unexpected trailer"),
            "test result: FAILED. 1 passed; 1 failed; 0 ignored;".into(),
            "test result:".into(),
        ] {
            let err = CargoCounts::parse(&format!("{success}\n{bad}\n{success}")).unwrap_err();
            assert!(err.to_string().contains("summary 2"), "{err}: {bad}");
        }
        for counter in ["2 passed", "1 ignored", "2 measured", "3 filtered"] {
            let excessive = success.replace(
                counter,
                &counter.replace(['1', '2', '3'], &usize::MAX.to_string()),
            );
            let err = CargoCounts::parse(&format!("{excessive}\n{success}")).unwrap_err();
            assert!(err.to_string().contains("overflow"), "{err}: {counter}");
        }
    }

    #[test]
    fn recognized_test_tools_require_reports_while_builds_use_exit_status() {
        for argv in [
            "[pytest]",
            "[./mvnw, test]",
            "[gradle, verify]",
            "[go, test, ./...]",
        ] {
            assert!(from_output(&command(argv), b"success").is_err(), "{argv}");
        }
        assert_eq!(from_output(&command("[cargo, build]"), b"").unwrap(), None);
        let mut check = command("[pytest]");
        check
            .reports
            .push(serde_norway::from_str("path: junit.xml\nformat: junit\n").unwrap());
        assert_eq!(from_output(&check, b"").unwrap(), None);
    }

    #[test]
    fn cargo_subcommands_stop_before_another_commands_arguments() {
        let counts = b"test result: ok. 5 passed; 0 failed; 1 ignored; 0 measured; 3 filtered out; finished in 0.01s\n";
        for argv in [
            "[cargo, t]",
            "[cargo.exe, +stable, --offline, --color, never, t, --locked]",
            "[cargo, +nightly, -Z, unstable-options, -C, crates, test]",
            "[cargo, --config, /opt/test.toml, --verbose, test, --lib]",
        ] {
            let check = command(argv);
            assert_eq!(from_output(&check, counts).unwrap(), Some(5), "{argv}");
            assert!(from_output(&check, b"").is_err());
        }
        for argv in [
            "[cargo, run, --, test]",
            "[cargo, build, --bin, test]",
            "[cargo, --config, test, build]",
            "[cargo, +stable, --help, test]",
            "[cargo, check, -p, t]",
        ] {
            assert_eq!(from_output(&command(argv), counts).unwrap(), None, "{argv}");
        }
    }

    #[test]
    fn test_tasks_require_counts_without_interpreting_script_values_or_exclusions() {
        for argv in [
            "[node, --test, orders.js]",
            "[node.exe, -r, setup, --test-reporter=junit, --test]",
            "[node, --import, setup, --test-reporter, junit, --test]",
            "[npm, run, test]",
            "[npm.cmd, test]",
            "[npm, --silent, t]",
            "[npm, --prefix, app, tst]",
            "[npm, run-script, --workspace, app, test]",
            "[pnpm, -C, app, run, test]",
            "[pnpm, -w, test]",
            "[yarn, run, test]",
            "[bun, test]",
            "[go, -C, app, test, ./...]",
            "[go, -C=app, test, ./...]",
            "[./gradlew, --offline, ':orders:test']",
            "[gradle, -g, cache, 'app:orders:test']",
            "[gradlew.bat, ':test']",
            "[mvn, surefire:test]",
            "[mvnw.cmd, failsafe:integration-test]",
            "[mvn, 'org.apache.maven.plugins:maven-surefire-plugin:3.5.4:test']",
            "[mvn, 'org.apache.maven.plugins:maven-failsafe-plugin:3.5.4:verify']",
        ] {
            let mut check = command(argv);
            assert!(from_output(&check, b"ok").is_err(), "{argv}");
            check
                .reports
                .push(serde_norway::from_str("path: tests.xml\nformat: junit\n").unwrap());
            assert_eq!(from_output(&check, b"ok").unwrap(), None, "{argv}");
        }
        for argv in [
            "[node, --, --test]",
            "[node, script.js, --test]",
            "[node, -e, code, --test]",
            "[node, --import, --test, script.js]",
            "[node, --test-reporter, junit, app.js]",
            "[npm, run, build, --, test]",
            "[npm, run, t]",
            "[npm, --workspace, test, run, build]",
            "[npm, --help, test]",
            "[pnpm, --filter, test, run, lint]",
            "[bun, run, file.js, test]",
            "[go, mod, verify]",
            "[go, run, ., test]",
            "[go, -C, test, build]",
            "[gradle, build, -x, test]",
            "[gradle, assemble, --exclude-task, ':orders:test']",
            "[gradle, -p, test, tasks]",
            "[gradle, build, '--exclude-task=:test']",
            "[mvn, 'custom:test', -Dgoal=test]",
        ] {
            assert_eq!(from_output(&command(argv), b"").unwrap(), None, "{argv}");
        }
    }

    #[test]
    fn maven_options_cannot_select_or_hide_test_goals() {
        for argv in [
            "[mvn, -pl, test, compile]",
            "[mvnw, --activate-profiles, verify, validate]",
            "[mvn, -f, test, -s, verify, package]",
            "[mvn, --resume-from, test, dependency:tree]",
            "[mvn, -D, test, --log-file, verify, clean]",
            "[mvn, '--projects=test', compile]",
        ] {
            assert_eq!(from_output(&command(argv), b"").unwrap(), None, "{argv}");
        }
        for argv in [
            "[mvn, -pl, test, test]",
            "[mvn, --projects, verify, surefire:test]",
            "[mvnw.cmd, '-Ptest', verify]",
            "[mvn, '-Dtest=Orders', '--projects=app', test]",
            "[mvn, -V, test]",
        ] {
            assert!(from_output(&command(argv), b"ok").is_err(), "{argv}");
        }
    }

    #[test]
    fn pytest_module_launches_require_counts_without_guessing_script_arguments() {
        for argv in [
            "[py.test]",
            "[py.test.exe]",
            "[python, -m, pytest]",
            "[python3.12, -B, -E, -P, -m, pytest, -q]",
            "[/usr/local/bin/python3, -Impytest]",
            "[./venv/python3.13.exe, -W, ignore, -Xdev, -m, pytest.__main__]",
            "[py.exe, '-3.12', -m, pytest]",
            "[python, --check-hash-based-pycs, default, -X, dev, -m, pytest]",
        ] {
            let mut check = command(argv);
            assert!(from_output(&check, b"1 skipped").is_err(), "{argv}");
            check
                .reports
                .push(serde_norway::from_str("path: result.xml\nformat: junit\n").unwrap());
            assert_eq!(from_output(&check, b"").unwrap(), None);
        }
        for argv in [
            "[]",
            "[python]",
            "[python3, -m]",
            "[python3, -m, argparse, -m, pytest]",
            "[python, -c, pass, -m, pytest]",
            "[python, -cprint, -m, pytest]",
            "[python, -, -m, pytest]",
            "[python, --, -m, pytest]",
            "[python, script.py, -m, pytest]",
            "[python, -W, -m, pytest]",
            "[python3.12.0, -m, pytest]",
            "[python-tools, -m, pytest]",
            "[python3.abc, -m, pytest]",
            "[python2., -m, pytest]",
            "[sh, -c, 'python -m pytest']",
        ] {
            assert_eq!(from_output(&command(argv), b"").unwrap(), None, "{argv}");
        }
    }
}
