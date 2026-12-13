//! Pure decisions over producer-attributed test cases in two immutable inputs.

use serde::{Deserialize, Serialize};
use std::collections::{BTreeSet, HashMap, HashSet};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", tag = "status")]
pub enum TestOutcome {
    Passed,
    Failure { types: Vec<String> },
    Error,
    Skipped,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TestCase {
    pub file: String,
    pub classname: String,
    pub name: String,
    pub outcome: TestOutcome,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct FileProof {
    pub file: String,
    pub executed: usize,
    pub counterexamples: usize,
}

/// A specific changed test that must distinguish the current and old code.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq, PartialOrd, Ord)]
#[serde(deny_unknown_fields)]
pub struct RequiredCounterexample {
    pub file: String,
    pub classname: String,
    pub name: String,
}

#[derive(Debug, Serialize)]
pub struct CaseProof {
    #[serde(flatten)]
    pub target: RequiredCounterexample,
    /// True only after a current pass and a permitted old-code assertion failure.
    pub counterexample: bool,
}

#[derive(Debug)]
pub struct Comparison {
    pub files: Vec<FileProof>,
    pub cases: Vec<CaseProof>,
}

type Identity<'a> = (&'a str, &'a str, &'a str);
#[derive(Default)]
struct FileCounts {
    executed: usize,
    counterexamples: usize,
}

struct Inventory<'a> {
    failed_by_case: HashMap<Identity<'a>, bool>,
    files: HashMap<&'a str, FileCounts>,
    passed: bool,
}

/// Exact names shared by ordinary report selectors and paired assertions.
pub fn valid_case_field(field: &str) -> bool {
    !field.is_empty()
        && field.trim() == field
        && field.len() <= 1024
        && !field.chars().any(char::is_control)
}

impl RequiredCounterexample {
    fn identity(&self) -> Identity<'_> {
        (&self.file, &self.classname, &self.name)
    }

    /// Shared by the policy loader and callers of the pure decision API.
    pub fn validate_set(cases: &[Self]) -> Result<(), String> {
        if cases.len() > 256 {
            return Err("required_counterexamples exceeds 256 cases".into());
        }
        let mut unique = BTreeSet::new();
        for case in cases {
            if !valid_case_field(&case.file)
                || !valid_case_field(&case.classname)
                || !valid_case_field(&case.name)
            {
                return Err("required_counterexamples needs exact nonempty file, classname and name fields of at most 1024 bytes without control characters or surrounding whitespace".into());
            }
            if !unique.insert(case) {
                return Err(format!(
                    "Duplicate required_counterexamples identity: {} {}#{}",
                    case.file, case.classname, case.name
                ));
            }
        }
        Ok(())
    }
}

fn inventory<'a>(
    cases: &'a [TestCase],
    selected: &'a BTreeSet<String>,
    allowed: &HashSet<&str>,
) -> Result<Inventory<'a>, String> {
    // Validate uniqueness across the whole report. Index each identity once,
    // then compare only the cases from selected files. Output order comes
    // from the caller's selectors and the sorted file set.
    let mut failed_by_case = HashMap::with_capacity(cases.len());
    // The selection index doubles as the per-file accumulator. Report order
    // does not affect output order, which still follows the sorted selection.
    let mut files: HashMap<_, _> = selected
        .iter()
        .map(|file| (file.as_str(), FileCounts::default()))
        .collect();
    let mut passed = true;
    let mut all_selected = true;
    for case in cases {
        let identity = (
            case.file.as_str(),
            case.classname.as_str(),
            case.name.as_str(),
        );
        let failed = matches!(case.outcome, TestOutcome::Failure { .. });
        if case.file.is_empty()
            || case.name.trim().is_empty()
            || failed_by_case.insert(identity, failed).is_some()
        {
            return Err("Test report contains missing or duplicate case identities".into());
        }
        let counts = files.get_mut(case.file.as_str());
        match &case.outcome {
            TestOutcome::Error => return Err("Test report contains an execution error".into()),
            TestOutcome::Failure { types }
                if types.is_empty()
                    || types.iter().any(|kind| !allowed.contains(kind.as_str())) =>
            {
                return Err("Test failure has an unknown or missing assertion type".into());
            }
            TestOutcome::Skipped if counts.is_some() => {
                return Err("Selected test case was skipped".into());
            }
            _ => {}
        }
        // Any current failure prevents proof, including outside the selection.
        passed &= !failed;
        if let Some(counts) = counts {
            counts.executed += 1;
            counts.counterexamples += usize::from(failed);
        } else {
            all_selected = false;
        }
    }
    for file in selected {
        if files[file.as_str()].executed == 0 {
            return Err(format!("Selected test file was not executed: {file}"));
        }
    }
    if !all_selected {
        failed_by_case.retain(|(file, _, _), _| files.contains_key(*file));
    }
    Ok(Inventory {
        failed_by_case,
        files,
        passed,
    })
}

fn require_cases(
    inventory: &Inventory<'_>,
    required: &[RequiredCounterexample],
) -> Result<(), String> {
    RequiredCounterexample::validate_set(required)?;
    for target in required {
        if !inventory.failed_by_case.contains_key(&target.identity()) {
            return Err(format!(
                "Required counterexample was not executed in a selected changed test file: {} {}#{}",
                target.file, target.classname, target.name
            ));
        }
    }
    Ok(())
}

pub fn current_passes(
    cases: &[TestCase],
    selected: &BTreeSet<String>,
    allowed: &[String],
) -> Result<bool, String> {
    current_passes_with_required(cases, selected, allowed, &[])
}

pub fn current_passes_with_required(
    cases: &[TestCase],
    selected: &BTreeSet<String>,
    allowed: &[String],
    required: &[RequiredCounterexample],
) -> Result<bool, String> {
    let allowed = allowed.iter().map(String::as_str).collect();
    let current = inventory(cases, selected, &allowed)?;
    require_cases(&current, required)?;
    Ok(current.passed)
}

pub fn compare(
    current: &[TestCase],
    baseline: &[TestCase],
    selected: &BTreeSet<String>,
    allowed: &[String],
) -> Result<Vec<FileProof>, String> {
    Ok(compare_with_required(current, baseline, selected, allowed, &[])?.files)
}

pub fn compare_with_required(
    current: &[TestCase],
    baseline: &[TestCase],
    selected: &BTreeSet<String>,
    allowed: &[String],
    required: &[RequiredCounterexample],
) -> Result<Comparison, String> {
    if selected.is_empty() {
        return Err("No test files selected for effectiveness proof".into());
    }
    let allowed = allowed.iter().map(String::as_str).collect();
    let observed = inventory(current, selected, &allowed)?;
    require_cases(&observed, required)?;
    if !observed.passed {
        return Err("Current tests did not pass".into());
    }
    let baseline = inventory(baseline, selected, &allowed)?;
    if observed.failed_by_case.len() != baseline.failed_by_case.len()
        || observed
            .failed_by_case
            .keys()
            .any(|key| !baseline.failed_by_case.contains_key(key))
    {
        return Err("Selected test case identities differ between snapshots".into());
    }
    let files = selected
        .iter()
        .map(|file| {
            let counts = &baseline.files[file.as_str()];
            FileProof {
                file: file.clone(),
                executed: counts.executed,
                counterexamples: counts.counterexamples,
            }
        })
        .collect();
    let cases = required
        .iter()
        .map(|target| CaseProof {
            target: target.clone(),
            counterexample: baseline.failed_by_case[&target.identity()],
        })
        .collect();
    Ok(Comparison { files, cases })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn case(file: &str, outcome: TestOutcome) -> TestCase {
        TestCase {
            file: file.into(),
            classname: "Suite".into(),
            name: "behavior".into(),
            outcome,
        }
    }

    #[test]
    fn required_cases_cannot_borrow_another_assertion_from_the_same_file() {
        let selected = BTreeSet::from(["orders".into()]);
        let allowed = vec!["AssertionError".into()];
        let mut current = vec![
            case("orders", TestOutcome::Passed),
            case("orders", TestOutcome::Passed),
            case("control", TestOutcome::Skipped),
        ];
        current[0].name = "invoice".into();
        let mut old = current.clone();
        old[0].outcome = TestOutcome::Failure {
            types: allowed.clone(),
        };
        old.reverse();
        let target = |file: &str, name: &str| RequiredCounterexample {
            file: file.into(),
            classname: "Suite".into(),
            name: name.into(),
        };
        let requested = [target("orders", "behavior"), target("orders", "invoice")];
        let duplicate = [requested[0].clone(), requested[0].clone()];
        assert!(current_passes_with_required(&current, &selected, &allowed, &duplicate).is_err());
        assert!(compare_with_required(&current, &old, &selected, &allowed, &duplicate).is_err());
        assert!(RequiredCounterexample::validate_set(&[target("orders", " ")]).is_err());
        assert!(RequiredCounterexample::validate_set(&vec![requested[0].clone(); 257]).is_err());
        assert!(current_passes_with_required(&current, &selected, &allowed, &requested).unwrap());
        let proof = compare_with_required(&current, &old, &selected, &allowed, &requested).unwrap();
        assert_eq!(
            (proof.files[0].executed, proof.files[0].counterexamples),
            (2, 1)
        );
        assert_eq!(proof.cases[0].target, requested[0]);
        assert!(!proof.cases[0].counterexample);
        assert!(proof.cases[1].counterexample);
        old[1].outcome = TestOutcome::Failure {
            types: allowed.clone(),
        };
        assert!(
            compare_with_required(&current, &old, &selected, &allowed, &requested)
                .unwrap()
                .cases
                .iter()
                .all(|case| case.counterexample)
        );
        for wrong in [
            target("control", "behavior"),
            target("orders", "absent"),
            RequiredCounterexample {
                classname: "Other".into(),
                ..requested[0].clone()
            },
        ] {
            assert!(
                compare_with_required(&current, &old, &selected, &allowed, &[wrong])
                    .unwrap_err()
                    .contains("Required counterexample")
            );
        }
        old[1].name = "replacement".into();
        assert!(
            compare_with_required(&current, &old, &selected, &allowed, &requested)
                .unwrap_err()
                .contains("identities differ")
        );
        current.push(current[2].clone());
        assert!(current_passes(&current, &selected, &allowed).is_err());
    }
    #[test]
    fn selected_file_counts_are_ordered_and_unselected_failures_still_block_current() {
        let selected = BTreeSet::from(["a".into(), "b".into()]);
        let allowed = vec!["AssertionError".into()];
        let failure = TestOutcome::Failure {
            types: allowed.clone(),
        };
        let mut current = [
            case("b", TestOutcome::Passed),
            case("other", TestOutcome::Passed),
            case("a", TestOutcome::Passed),
            case("b", TestOutcome::Passed),
        ];
        current[3].name = "second".into();
        let mut baseline = current.clone();
        for case in &mut baseline[..3] {
            case.outcome = failure.clone();
        }
        baseline.reverse();
        let proof = compare(&current, &baseline, &selected, &allowed).unwrap();
        let counts: Vec<_> = proof
            .iter()
            .map(|p| (p.file.as_str(), p.executed, p.counterexamples))
            .collect();
        assert_eq!(counts, [("a", 1, 1), ("b", 2, 1)]);
        current[1].outcome = failure;
        assert!(!current_passes(&current, &selected, &allowed).unwrap());
        assert_eq!(
            compare(&current, &baseline, &selected, &allowed).unwrap_err(),
            "Current tests did not pass"
        );
    }

    #[test]
    fn each_file_needs_its_own_counterexample_and_complete_comparable_cases() {
        let allowed = vec!["AssertionError".into()];
        let selected = BTreeSet::from(["a.rs".into(), "b.rs".into()]);
        let current = vec![
            case("a.rs", TestOutcome::Passed),
            case("b.rs", TestOutcome::Passed),
        ];
        let mut base = current.clone();
        base[0].outcome = TestOutcome::Failure {
            types: allowed.clone(),
        };
        let proof = compare(&current, &base, &selected, &allowed).unwrap();
        assert_eq!((proof[0].counterexamples, proof[1].counterexamples), (1, 0));
        base[1].outcome = base[0].outcome.clone();
        assert!(
            compare(&current, &base, &selected, &allowed)
                .unwrap()
                .iter()
                .all(|file| file.counterexamples == 1)
        );
        for outcome in [
            TestOutcome::Error,
            TestOutcome::Skipped,
            TestOutcome::Failure { types: vec![] },
            TestOutcome::Failure {
                types: vec!["MissingSymbol".into()],
            },
        ] {
            base[0].outcome = outcome;
            assert!(compare(&current, &base, &selected, &allowed).is_err());
        }
        assert!(compare(&current, &current[..1], &selected, &allowed).is_err());
        let mut duplicate = current.clone();
        duplicate.push(current[0].clone());
        assert!(current_passes(&duplicate, &selected, &allowed).is_err());
        base = current.clone();
        base[0].name = "different".into();
        assert!(compare(&current, &base, &selected, &allowed).is_err());
        base[0].outcome = TestOutcome::Failure {
            types: allowed.clone(),
        };
        assert!(!current_passes(&base, &selected, &allowed).unwrap());
        assert!(compare(&base, &base, &selected, &allowed).is_err());
        assert!(compare(&current, &current, &BTreeSet::new(), &allowed).is_err());
        base[0].file.clear();
        assert!(current_passes(&base, &selected, &allowed).is_err());
    }
}
