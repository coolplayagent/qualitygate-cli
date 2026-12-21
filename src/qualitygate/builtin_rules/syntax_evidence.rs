//! Assemble stable rule evidence from a complete syntax match.
use crate::{
    domain::{Diagnostic, Range, rule_guidance},
    report_evidence::report::diagnostic,
};
use std::ops::Range as Bytes;

pub(crate) fn span_diagnostic(
    id: &str,
    path: &str,
    expected: &str,
    kind: &str,
    lines: Range,
    bytes: Bytes<usize>,
    guidance: Option<&rule_guidance::Diagnostic>,
) -> Diagnostic {
    let evidence = serde_json::json!({
        "language": expected,
        "node_kind": kind,
        "analysis": "syntax",
        "resolution": "file-local lexical bindings only"
    });
    let (message, fix) = match guidance {
        Some(text) => (text.message.clone(), text.fix.as_str()),
        None => (
            format!("Changed syntax matches review rule {id}"),
            "Review this syntax in context; runtime values, cross-file types and dynamic commands are not resolved",
        ),
    };
    diagnostic(
        id,
        Some(path),
        Some(lines),
        message,
        evidence,
        fix,
        &format!("{path}:{}:{}:{kind}", bytes.start, bytes.end),
    )
}
