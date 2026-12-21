//! YAML review uses parser events, without constructing or expanding alias values.
use crate::{adapters::syntax::review, domain::Range};
use anyhow::{Context, Result, ensure};
use saphyr_parser::{Event, Parser, ScalarStyle};
use std::{collections::BTreeSet, time::Instant};

#[derive(Clone, Copy)]
struct Collection {
    key: bool,
    mapping: bool,
    visible: bool,
}

pub(crate) fn scan(
    bytes: &[u8],
    lines: &BTreeSet<usize>,
    deadline: Instant,
    mut emit: impl FnMut(Range, std::ops::Range<usize>) -> Result<()>,
) -> Result<()> {
    ensure!(
        bytes.len() <= review::MAX_BYTES,
        "YAML review source exceeds 4 MiB"
    );
    let input = std::str::from_utf8(bytes).context("YAML source is not UTF-8")?;
    let mut stack = Vec::<Collection>::new();
    for (i, event) in Parser::new_from_str(input).enumerate() {
        ensure!(
            i < review::MAX_WORK && Instant::now() < deadline,
            "YAML syntax review budget exceeded"
        );
        let (event, span) = event.context("Incomplete YAML syntax")?;
        match event {
            Event::MappingEnd | Event::SequenceEnd => {
                stack.pop().context("Unmatched YAML collection end")?;
                continue;
            }
            Event::StreamStart
            | Event::StreamEnd
            | Event::DocumentStart(_)
            | Event::DocumentEnd => continue,
            _ => (),
        }
        let visible = stack.last_mut().is_none_or(|owner| {
            let visible = owner.visible && !owner.key;
            if owner.mapping {
                owner.key = !owner.key
            }
            visible
        });
        match event {
            Event::MappingStart(..) | Event::SequenceStart(..) => {
                ensure!(stack.len() < 64, "YAML review nesting exceeds 64 levels");
                let mapping = matches!(event, Event::MappingStart(..));
                stack.push(Collection {
                    key: mapping,
                    mapping,
                    visible,
                });
            }
            Event::Scalar(text, ScalarStyle::Plain, _, tag)
                if visible
                    && tag.is_none()
                    && lines.contains(&span.start.line())
                    && text.strip_suffix(';').is_some_and(numeric) =>
            {
                let line = span.start.line();
                emit(
                    Range {
                        start_line: line,
                        end_line: line,
                    },
                    span.start.index()..span.end.index(),
                )?;
            }
            _ => (),
        }
    }
    ensure!(
        stack.is_empty() && Instant::now() < deadline,
        "YAML review incomplete"
    );
    Ok(())
}

fn numeric(value: &str) -> bool {
    let value = value.strip_prefix(['+', '-']).unwrap_or(value);
    if value.starts_with(['+', '-']) || !value.as_bytes().iter().any(u8::is_ascii_digit) {
        return false;
    }
    for (prefix, radix) in [("0x", 16), ("0o", 8), ("0b", 2)] {
        if let Some(digits) = value.strip_prefix(prefix) {
            return !digits.is_empty() && digits.chars().all(|c| c.is_digit(radix));
        }
    }
    value.parse::<f64>().is_ok()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    #[test]
    fn yaml_uses_plain_value_events_and_real_line_markers() {
        let text = "阈值: 2097152; # comment\nitems: [1;, '-2;', \"3;\", {v: -0.5e+2;}]\n7;: plain\nbody: |\n  n: 6;\n---\nkey: &value 0xFF;\na: *value\nb: !!str 8;\n";
        let mut rows = Vec::new();
        let deadline = Instant::now() + Duration::from_secs(2);
        scan(
            text.as_bytes(),
            &[1, 2, 3, 4, 5, 7, 8, 9].into(),
            deadline,
            |lines, anchor| {
                rows.push((lines.start_line, anchor.start));
                Ok(())
            },
        )
        .unwrap();
        assert_eq!(
            rows.iter().map(|(line, _)| *line).collect::<Vec<_>>(),
            [1, 2, 2, 7]
        );
        assert!(rows.windows(2).all(|pair| pair[0].1 < pair[1].1));
        for bad in [
            "", "true", "3.0.1", "0x", "0o9", "1e", "inf", "1.0;", "--2", "+-1",
        ] {
            assert!(!numeric(bad));
        }
        for good in ["-3", "+5", "0b10", "0o73", ".2", "1e-8"] {
            assert!(numeric(good))
        }
    }

    #[test]
    fn malformed_deep_and_expired_yaml_cannot_pass() {
        for text in [
            vec![0xff],
            b"a: [".to_vec(),
            format!("{}1;{}", "[".repeat(65), "]".repeat(65)).into_bytes(),
        ] {
            assert!(
                scan(
                    &text,
                    &[1].into(),
                    Instant::now() + Duration::from_secs(1),
                    |_, _| Ok(())
                )
                .is_err()
            );
        }
        assert!(scan(b"a: 1;", &[1].into(), Instant::now(), |_, _| Ok(())).is_err());
    }
}
