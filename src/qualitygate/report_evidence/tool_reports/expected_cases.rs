//! Index only the JUnit identities that the report contract requires.
use super::junit_validation::Status;
use crate::config::ExpectedJUnitCase;
use serde::Serialize;
use std::collections::HashMap;

#[derive(Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
enum Outcome {
    Missing,
    Passed,
    Failed,
    Skipped,
    Disabled,
    Flaky,
    Ambiguous,
}

pub struct ExpectedCases<'a> {
    selectors: &'a [ExpectedJUnitCase],
    positions: HashMap<(&'a str, &'a str), usize>,
    outcomes: Vec<Outcome>,
}

impl<'a> ExpectedCases<'a> {
    pub(super) fn new(selectors: &'a [ExpectedJUnitCase]) -> Self {
        Self {
            selectors,
            positions: selectors
                .iter()
                .enumerate()
                .map(|(position, case)| ((case.classname.as_str(), case.name.as_str()), position))
                .collect(),
            outcomes: vec![Outcome::Missing; selectors.len()],
        }
    }

    pub(super) fn observe(&mut self, case: roxmltree::Node<'_, '_>, outcome: Status) {
        if self.outcomes.is_empty() {
            return;
        }
        let (Some(classname), Some(name)) = (case.attribute("classname"), case.attribute("name"))
        else {
            return;
        };
        if let Some(&position) = self.positions.get(&(classname, name)) {
            let state = &mut self.outcomes[position];
            *state = match (*state, outcome) {
                (Outcome::Missing, Status::Passed) => Outcome::Passed,
                (Outcome::Missing, Status::Skipped) => Outcome::Skipped,
                (Outcome::Missing, Status::Disabled) => Outcome::Disabled,
                (Outcome::Missing, Status::Flaky) => Outcome::Flaky,
                (Outcome::Missing, Status::Failed | Status::Error) => Outcome::Failed,
                _ => Outcome::Ambiguous,
            };
        }
    }

    /// Record every selector in declaration order, including unresolved identities.
    pub fn evidence(&self, report_path: &str) -> (serde_json::Value, Option<String>) {
        let mut gap = None;
        let cases = self
            .selectors
            .iter()
            .zip(&self.outcomes)
            .map(|(case, outcome)| {
                let reason = match outcome {
                    Outcome::Missing => Some("missing"),
                    Outcome::Ambiguous => Some("ambiguous"),
                    Outcome::Skipped => Some("skipped"),
                    Outcome::Disabled => Some("disabled"),
                    _ => None,
                };
                if let Some(reason) = reason {
                    gap.get_or_insert_with(|| {
                        format!(
                            "Expected JUnit case {}#{} is {reason} in {report_path}",
                            case.classname, case.name
                        )
                    });
                }
                serde_json::json!({"classname":case.classname, "name":case.name, "outcome":outcome})
            })
            .collect();
        (serde_json::Value::Array(cases), gap)
    }
}
