//! Positions from a single file-local pass. No tree handles, configured names,
//! messages or decisions survive the pass.
use anyhow::{Result, bail};
use std::ops::Range;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Signal {
    Buffer,
    FormatType,
    FormatCount,
    Allocation,
    Layout,
    Atomic,
    Partial,
    Protocol,
    Subtraction,
    TestState,
    Tristate,
    Macro,
    ByteOrder,
    Timer,
}

impl Signal {
    pub(crate) fn for_id(id: &str) -> Result<Self> {
        Ok(match id {
            "c-buffer-missing-terminator" => Self::Buffer,
            "c-format-type-mismatch" => Self::FormatType,
            "c-format-argument-count" => Self::FormatCount,
            "c-unchecked-allocation" => Self::Allocation,
            "c-shared-struct-layout" => Self::Layout,
            "c-atomic-read-then-write" => Self::Atomic,
            "c-partial-initialization" => Self::Partial,
            "c-protocol-case-sensitive" => Self::Protocol,
            "c-unsigned-subtraction" => Self::Subtraction,
            "cpp-shared-test-state" => Self::TestState,
            "c-tristate-negative-only" => Self::Tristate,
            "c-macro-loop-variable" => Self::Macro,
            "c-inconsistent-byte-order" => Self::ByteOrder,
            "c-timer-missing-data" => Self::Timer,
            _ => bail!("Unsupported C/C++ review rule: {id}"),
        })
    }
}

/// Retain a bounded explanation without capturing raw source or a policy decision.
#[derive(Clone, Copy, Debug)]
pub(crate) enum Observation {
    Syntax,
    Layout(&'static str),
    Slots {
        expected: usize,
        supplied: usize,
    },
    Conversion {
        argument: usize,
        expected: &'static str,
        observed: &'static str,
    },
    Fields {
        assigned: usize,
        declared: Option<usize>,
    },
}

#[derive(Debug)]
pub(crate) struct Site {
    pub observation: Observation,
    pub signal: Signal,
    pub kind: &'static str,
    pub lines: crate::domain::Range,
    pub bytes: Range<usize>,
    pub name: Option<Range<usize>>,
    pub related_line: Option<usize>,
}
