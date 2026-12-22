//! Bound serialized report evidence without allocating a JSON copy.

use anyhow::Result;
use serde::Serialize;
use std::io::{self, Write};

pub(crate) const MAX_BYTES: usize = 16 * 1024 * 1024;

pub struct Budget {
    remaining: usize,
    overflow: String,
}

impl Budget {
    pub(crate) fn new(subject: &'static str) -> Self {
        Self::with_limit(subject, MAX_BYTES)
    }

    pub(crate) fn with_limit(subject: &'static str, limit: usize) -> Self {
        let message = if limit == MAX_BYTES {
            format!("{subject} exceed 16 MiB")
        } else {
            format!("{subject} exceed {limit} bytes")
        };
        Self::with_message(limit, message)
    }

    pub fn with_message(limit: usize, overflow: impl Into<String>) -> Self {
        Self {
            remaining: limit,
            overflow: overflow.into(),
        }
    }

    pub fn charge(&mut self, value: &impl Serialize) -> Result<()> {
        serde_json::to_writer(self, value)?;
        Ok(())
    }

    pub(crate) fn push<T: Serialize>(&mut self, retained: &mut Vec<T>, value: T) -> Result<()> {
        self.charge(&value)?;
        retained.push(value);
        Ok(())
    }
}

impl Write for Budget {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        self.remaining = self
            .remaining
            .checked_sub(bytes.len())
            .ok_or_else(|| io::Error::other(self.overflow.clone()))?;
        Ok(bytes.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn serialized_budget_counts_json_escaping_and_rejects_before_copying_output() {
        let mut budget = Budget::with_limit("results", 8);
        budget.charge(&"\u{0001}").unwrap();
        assert_eq!(budget.remaining, 0);
        assert!(
            budget
                .charge(&0)
                .unwrap_err()
                .to_string()
                .contains("8 bytes")
        );

        let mut budget = Budget::new("locations");
        budget.charge(&"x".repeat(MAX_BYTES - 2)).unwrap();
        assert_eq!(budget.remaining, 0);
        assert!(budget.charge(&0).is_err());
    }

    #[test]
    fn rejected_values_are_not_appended_to_retained_evidence() {
        let mut budget = Budget::with_limit("Normalized diagnostics", 8);
        let mut retained = Vec::new();
        budget.push(&mut retained, "1234").unwrap();
        assert!(budget.push(&mut retained, "abc").is_err());
        assert_eq!(retained, ["1234"]);
    }
}
