//! Compile directly with rustc on the host. Miri only interprets libtest once
//! for discovery, then receives exact names instead of dozens of substrings.

use std::collections::BTreeSet;
use std::io::{self, BufRead, BufReader, Error, Read, Write};
use std::path::Path;

const MAX_BYTES: u64 = 4 * 1024 * 1024;
const MAX_CASES: usize = 10_000;
const MAX_ARGUMENT_BYTES: usize = 128 * 1024;
const EVOLUTION: &str = "policy_lifecycle::evolution::";
const PILOT: &str = "pilot_acceptance::pilot_contracts::tests::";
const FEEDBACK: &str = "repair_feedback::feedback_projection::";

fn count_label(n: usize) -> String {
    format!("{n} test{}", if n == 1 { "" } else { "s" })
}

fn bounded(reader: impl Read, mut echo: impl Write) -> io::Result<String> {
    let mut text = String::new();
    let mut lines = BufReader::new(reader.take(MAX_BYTES + 1));
    loop {
        let start = text.len();
        if lines.read_line(&mut text)? == 0 {
            return Ok(text);
        }
        if text.len() as u64 > MAX_BYTES {
            return Err(Error::other("Miri output exceeds 4 MiB"));
        }
        echo.write_all(&text.as_bytes()[start..])?;
    }
}

fn valid_path(path: &str) -> bool {
    path.split("::").all(|part| {
        !part.is_empty() && part.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_')
    })
}

fn inventory(text: &str) -> io::Result<BTreeSet<&str>> {
    let mut lines = text.lines().filter(|line| !line.is_empty());
    let summary = lines
        .next_back()
        .ok_or_else(|| Error::other("empty Miri list"))?;
    let mut tests = BTreeSet::new();
    for line in lines {
        let name = line
            .strip_suffix(": test")
            .ok_or_else(|| Error::other("invalid Miri test line"))?;
        if tests.len() >= MAX_CASES || !valid_path(name) || !tests.insert(name) {
            return Err(Error::other(
                "invalid, duplicate or excessive Miri test name",
            ));
        }
    }
    if tests.is_empty() || summary != format!("{}, 0 benchmarks", count_label(tests.len())) {
        return Err(Error::other("incomplete Miri test inventory"));
    }
    Ok(tests)
}

fn shard_for(name: &str) -> &'static str {
    if name.starts_with(EVOLUTION) {
        "evolution"
    } else if name.starts_with(FEEDBACK) {
        "feedback"
    } else if let Some(test) = name.strip_prefix(PILOT) {
        if test.starts_with('v') {
            "pilot-versions"
        } else {
            "pilot-base"
        }
    } else {
        "other-domain"
    }
}

struct Plan<'a> {
    total: usize,
    names: Vec<&'a str>,
    lanes: usize,
}

impl<'a> Plan<'a> {
    fn select(all: &'a str, modules: &str, shard: &str) -> io::Result<Self> {
        let mut prefixes = BTreeSet::new();
        for prefix in modules.split_whitespace() {
            if !prefix.strip_suffix("::").is_some_and(valid_path) || !prefixes.insert(prefix) {
                return Err(Error::other("invalid or duplicate pure Miri module"));
            }
        }
        let tests = inventory(all)?;
        let total = tests.len();
        let mut names: Vec<_> = tests
            .into_iter()
            .filter(|name| shard_for(name) == shard && prefixes.iter().any(|p| name.starts_with(p)))
            .collect();
        if names.is_empty() {
            return Err(Error::other("unknown or empty Miri shard"));
        }
        // Adjacent version modules often start with a costly audit and end
        // with cheap rejection cases. Alternate direction before striping to
        // avoid assigning all first cases in even-sized modules to one lane.
        if shard == "pilot-versions" {
            let modules = names.chunk_by_mut(|left, right| {
                left.rsplit_once("::").unwrap().0 == right.rsplit_once("::").unwrap().0
            });
            for module in modules.skip(1).step_by(2) {
                module.reverse();
            }
        }
        let lanes = if matches!(
            shard,
            "pilot-base" | "pilot-versions" | "feedback" | "other-domain"
        ) {
            names.len().min(2)
        } else {
            1
        };
        Ok(Self {
            total,
            names,
            lanes,
        })
    }

    fn lane(&self, index: usize) -> io::Result<Vec<&'a str>> {
        if index >= self.lanes {
            return Err(Error::other("invalid Miri lane"));
        }
        let names: Vec<_> = self
            .names
            .iter()
            .copied()
            .enumerate()
            .filter_map(|(i, name)| (index == i % self.lanes).then_some(name))
            .collect();
        if names.iter().map(|name| name.len() + 1).sum::<usize>() > MAX_ARGUMENT_BYTES {
            return Err(Error::other(
                "Miri exact filters exceed the argument budget",
            ));
        }
        Ok(names)
    }

    fn write(&self, dir: &Path, shard: &str) -> io::Result<()> {
        let mut list = self.names.join(": test\n");
        list.push_str(&format!(
            ": test\n\n{}, 0 benchmarks\n",
            count_label(self.names.len())
        ));
        std::fs::write(dir.join(format!("miri-tests-{shard}.txt")), list)?;
        for i in 0..self.lanes {
            let args = self.lane(i)?.join("\n") + "\n";
            std::fs::write(dir.join(format!("miri-{shard}-{i}.args")), args)?;
        }
        Ok(())
    }

    fn verify(&self, index: usize, output: &str) -> io::Result<()> {
        let expected = self.lane(index)?;
        let n = expected.len();
        let mut lines = output.lines().filter(|line| !line.is_empty());
        let header = format!("running {}", count_label(n));
        let summary = format!(
            "test result: ok. {n} passed; 0 failed; 0 ignored; 0 measured; {} filtered out;",
            self.total - n
        );
        if lines.next() != Some(header.as_str())
            || !lines.next_back().is_some_and(|s| s.starts_with(&summary))
        {
            return Err(Error::other("incomplete Miri run or mismatched counts"));
        }
        let mut missing: BTreeSet<_> = expected.into_iter().collect();
        for line in lines {
            let name = line
                .strip_prefix("test ")
                .and_then(|s| s.strip_suffix(" ... ok"));
            if !name.is_some_and(|name| missing.remove(name)) {
                return Err(Error::other(
                    "unexpected, repeated or unsuccessful Miri test",
                ));
            }
        }
        if let Some(name) = missing.first() {
            return Err(Error::other(format!("Miri did not run {name}")));
        }
        Ok(())
    }
}

#[cfg(not(test))]
fn main() -> io::Result<()> {
    let args: Vec<_> = std::env::args().skip(1).collect();
    let modules = std::env::var("PURE_DOMAIN_MODULES").map_err(Error::other)?;
    let temp = std::env::var("RUNNER_TEMP").map_err(Error::other)?;
    let dir = Path::new(&temp);
    match args.as_slice() {
        [mode, shard] if mode == "plan" => {
            let input = bounded(io::stdin().lock(), io::sink())?;
            let plan = Plan::select(&input, &modules, shard)?;
            std::fs::write(dir.join(format!("miri-all-{shard}.txt")), input.as_bytes())?;
            plan.write(dir, shard)?;
            println!("{}", plan.lanes);
            Ok(())
        }
        [mode, shard, lane]
            if mode == "verify"
                && matches!(
                    shard.as_str(),
                    "evolution" | "pilot-base" | "pilot-versions" | "feedback" | "other-domain"
                ) =>
        {
            let lane: usize = lane.parse().map_err(Error::other)?;
            let input = bounded(io::stdin().lock(), io::stdout().lock())?;
            // Preserve partial and mismatching runs too. Only job success
            // attests that both Cargo and the per-name comparison succeeded.
            std::fs::write(
                dir.join(format!("miri-run-{shard}-{lane}.log")),
                input.as_bytes(),
            )?;
            let file = std::fs::File::open(dir.join(format!("miri-all-{shard}.txt")))?;
            Plan::select(&bounded(file, io::sink())?, &modules, shard)?.verify(lane, &input)
        }
        _ => Err(Error::other("expected plan SHARD or verify SHARD LANE")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const LIST: &str = "pure::c: test
pure::b: test
pure::a: test
outer::pure::a: test
pure_io::a: test
policy_lifecycle::evolution::tests::rollback: test
pilot_acceptance::pilot_contracts::tests::base: test
pilot_acceptance::pilot_contracts::tests::v11::new: test
pilot_acceptance::pilot_contracts::other::keep: test
repair_feedback::feedback_projection::tests::budget: test

10 tests, 0 benchmarks\n";
    const MODULES: &str = "pure::\npolicy_lifecycle::evolution::\npilot_acceptance::pilot_contracts::\nrepair_feedback::feedback_projection::\n";

    #[test]
    fn miri_matrix_keeps_the_five_required_jobs_and_their_limits() {
        let yaml = std::fs::read_to_string(
            Path::new(env!("CARGO_MANIFEST_DIR")).join(".github/workflows/pr-checks.yml"),
        )
        .unwrap();
        let workflow: serde_norway::Value = serde_norway::from_str(&yaml).unwrap();
        let job = &workflow["jobs"]["miri"];
        let shards = job["strategy"]["matrix"]["shard"]
            .as_sequence()
            .unwrap()
            .iter()
            .map(|value| value.as_str().unwrap())
            .collect::<Vec<_>>();
        assert_eq!(shards.len(), 5);
        let actual: BTreeSet<_> = shards.iter().copied().collect();
        assert_eq!(
            actual,
            BTreeSet::from([
                "evolution",
                "pilot-base",
                "pilot-versions",
                "feedback",
                "other-domain"
            ])
        );
        assert_eq!(job["timeout-minutes"].as_u64(), Some(40));
        let selected: BTreeSet<_> = shards
            .into_iter()
            .flat_map(|shard| Plan::select(LIST, MODULES, shard).unwrap().names)
            .collect();
        assert_eq!(selected.len(), 8);
    }

    #[test]
    fn miri_job_membership_is_precise_disjoint_and_complete() {
        let tmp = tempfile::tempdir().unwrap();
        let mut assigned = BTreeSet::new();
        for (shard, expected) in [
            (
                "evolution",
                vec!["policy_lifecycle::evolution::tests::rollback"],
            ),
            (
                "pilot-base",
                vec!["pilot_acceptance::pilot_contracts::tests::base"],
            ),
            (
                "pilot-versions",
                vec!["pilot_acceptance::pilot_contracts::tests::v11::new"],
            ),
            (
                "feedback",
                vec!["repair_feedback::feedback_projection::tests::budget"],
            ),
            (
                "other-domain",
                vec![
                    "pilot_acceptance::pilot_contracts::other::keep",
                    "pure::a",
                    "pure::b",
                    "pure::c",
                ],
            ),
        ] {
            let plan = Plan::select(LIST, MODULES, shard).unwrap();
            assert_eq!(plan.names, expected);
            assert_eq!(plan.lanes, if shard == "other-domain" { 2 } else { 1 });
            plan.write(tmp.path(), shard).unwrap();
            let read = |name| std::fs::read_to_string(tmp.path().join(name)).unwrap();
            let artifact = read(format!("miri-tests-{shard}.txt"));
            assert_eq!(
                inventory(&artifact)
                    .unwrap()
                    .into_iter()
                    .collect::<Vec<_>>(),
                expected
            );
            for i in 0..plan.lanes {
                let args = read(format!("miri-{shard}-{i}.args"));
                assert_eq!(args.lines().collect::<Vec<_>>(), plan.lane(i).unwrap());
                for name in args.lines() {
                    assert!(expected.contains(&name) && assigned.insert(name.to_owned()));
                }
            }
            assert!(plan.lane(plan.lanes).is_err());
        }
        assert_eq!(assigned.len(), 8);
    }

    #[test]
    fn miri_long_jobs_split_work_without_losing_or_repeating_names() {
        let list = format!(
            "{FEEDBACK}a: test\n{FEEDBACK}b: test\nrepair_feedback::feedback_verification::replay: test\npure::schema: test\n\n4 tests, 0 benchmarks\n"
        );
        let modules = "pure:: repair_feedback::feedback_projection:: repair_feedback::feedback_verification::";
        let feedback = Plan::select(&list, modules, "feedback").unwrap();
        assert_eq!(feedback.lane(0).unwrap(), [format!("{FEEDBACK}a")]);
        assert_eq!(feedback.lane(1).unwrap(), [format!("{FEEDBACK}b")]);
        let plan = Plan::select(&list, modules, "other-domain").unwrap();
        assert_eq!(plan.lane(0).unwrap(), ["pure::schema"]);
        assert_eq!(
            plan.lane(1).unwrap(),
            ["repair_feedback::feedback_verification::replay"]
        );
        let versions = format!(
            "{PILOT}v11::a: test\n{PILOT}v11::b: test\n{PILOT}v11::c: test\n\n3 tests, 0 benchmarks\n"
        );
        let pilot = Plan::select(&versions, MODULES, "pilot-versions").unwrap();
        assert_eq!(pilot.lane(0).unwrap(), [pilot.names[0], pilot.names[2]]);
        assert_eq!(pilot.lane(1).unwrap(), [pilot.names[1]]);
    }

    #[test]
    fn miri_distributes_leading_audits_without_changing_version_membership() {
        let cases = ["v9::reject", "v8::audit", "v9::audit", "v8::reject"];
        let list = cases.map(|case| format!("{PILOT}{case}: test\n")).concat()
            + "\n4 tests, 0 benchmarks\n";
        let pilot = Plan::select(&list, MODULES, "pilot-versions").unwrap();
        assert_eq!(pilot.lanes, 2);
        let mut assigned = BTreeSet::new();
        for i in 0..pilot.lanes {
            let lane = pilot.lane(i).unwrap();
            assert_eq!(lane.iter().filter(|s| s.ends_with("::audit")).count(), 1);
            assert!(lane.into_iter().all(|name| assigned.insert(name)));
        }
        assert_eq!(assigned, inventory(&list).unwrap());
        assert!(pilot.lane(2).is_err());
    }

    #[test]
    fn miri_inventory_rejects_ambiguous_empty_and_unbounded_inputs() {
        for input in [
            "",
            "0 tests, 0 benchmarks",
            "mod::name: test",
            "a: test\n2 tests, 0 benchmarks",
            "a: test\na: test\n2 tests, 0 benchmarks",
            "--ignored: test\n1 test, 0 benchmarks",
            "a::b: benchmark\n1 test, 0 benchmarks",
            "x: test\n1 test, 0 benchmarks\npartial",
        ] {
            assert!(inventory(input).is_err(), "{input}");
        }
        for modules in ["", "unused::", "pure", "pure:: pure::", "::"] {
            assert!(Plan::select(LIST, modules, "other-domain").is_err());
        }
        assert!(Plan::select(LIST, MODULES, "unknown").is_err());
        let huge = format!(
            "pure::{}: test\n1 test, 0 benchmarks",
            "x".repeat(MAX_ARGUMENT_BYTES)
        );
        assert!(
            Plan::select(&huge, MODULES, "other-domain")
                .unwrap()
                .lane(0)
                .is_err()
        );
        assert!(bounded(io::repeat(b'x'), io::sink()).is_err());
        assert!(bounded(&[0xff][..], io::sink()).is_err());
    }

    #[test]
    fn miri_receipt_rejects_same_count_substitution_and_incomplete_execution() {
        let plan = Plan::select(LIST, "pure::", "other-domain").unwrap();
        let pass = "running 2 tests\ntest pure::c ... ok\ntest pure::a ... ok\n\ntest result: ok. 2 passed; 0 failed; 0 ignored; 0 measured; 8 filtered out; finished in 0.10s\n";
        let mut echo = Vec::new();
        let log = bounded(pass.as_bytes(), &mut echo).unwrap();
        assert_eq!(echo, pass.as_bytes());
        plan.verify(0, &log).unwrap();
        assert!(plan.verify(1, &log).is_err());
        for invalid in [
            pass.replace("pure::c", "pure::b"),
            pass.replace("pure::a", "pure::c"),
            pass.replace("test pure::a ... ok\n", ""),
            pass.replace(" ... ok", " ... ignored"),
            pass.replace(" ... ok", " ... FAILED"),
            pass.replace("0 ignored", "1 ignored"),
            pass.replace("8 filtered", "7 filtered"),
            pass.replace("running 2", "running 3"),
            pass.replace("test result: ok.", "test result: FAILED."),
            pass.split_once("test result").unwrap().0.to_owned(),
        ] {
            assert!(plan.verify(0, &invalid).is_err(), "{invalid}");
        }
    }
}
