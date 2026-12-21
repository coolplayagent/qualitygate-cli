//! Static printf-family formats. Count consumed slots separately from
//! checking the small set of argument types visible in this translation unit.
use super::{
    native_records::Types,
    native_review::{Observation, Signal, Site, operator},
    syntax::review::View,
};
use anyhow::{Result, ensure};
use tree_sitter::Node;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum Width {
    Int,
    Long,
    LongLong,
    Size,
    Max,
    Diff,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum Type {
    Signed(Width),
    Unsigned(Width),
    Float,
    LongDouble,
    Text,
    Pointer,
    OpaquePointer,
    Unknown,
}

impl Type {
    fn description(self) -> &'static str {
        use Type::*;
        match self {
            Signed(Width::Int) => "int",
            Unsigned(Width::Int) => "unsigned int",
            Signed(Width::Long) => "long",
            Unsigned(Width::Long) => "unsigned long",
            Signed(Width::LongLong) => "long long",
            Unsigned(Width::LongLong) => "unsigned long long",
            Signed(Width::Size) => "ssize_t",
            Unsigned(Width::Size) => "size_t",
            Signed(Width::Diff) => "ptrdiff_t",
            Unsigned(Width::Diff) => "unsigned ptrdiff_t",
            Signed(Width::Max) => "intmax_t",
            Unsigned(Width::Max) => "uintmax_t",
            Float => "double",
            LongDouble => "long double",
            Text => "char pointer",
            Pointer | OpaquePointer => "pointer",
            Unknown => "unknown",
        }
    }
}

#[derive(Clone, Copy)]
struct Operand {
    index: usize,
    expected: Type,
    unbounded: bool,
}

#[derive(Default)]
struct Format {
    operands: Vec<Operand>,
    slots: usize,
    positional: Option<bool>,
}

impl Format {
    fn consume(&mut self, position: Option<usize>, expected: Type, unbounded: bool) -> Option<()> {
        let numbered = position.is_some();
        if self
            .positional
            .replace(numbered)
            .is_some_and(|old| old != numbered)
        {
            return None;
        }
        let index = match position {
            Some(n) => n.checked_sub(1)?,
            None => self.slots,
        };
        self.slots = self.slots.max(index.checked_add(1)?);
        self.operands.push(Operand {
            index,
            expected,
            unbounded,
        });
        Some(())
    }
}

fn digits(input: &mut &[u8]) {
    while input.first().is_some_and(u8::is_ascii_digit) {
        *input = &input[1..]
    }
}

fn position(input: &mut &[u8]) -> Option<Option<usize>> {
    let before = *input;
    digits(input);
    if let Some(tail) = input.strip_prefix(b"$") {
        let number = std::str::from_utf8(&before[..before.len() - input.len()])
            .ok()?
            .parse()
            .ok()?;
        *input = tail;
        return Some(Some(number));
    }
    *input = before;
    Some(None)
}

fn size(input: &mut &[u8], format: &mut Format) -> Option<()> {
    if let Some(rest) = input.strip_prefix(b"*") {
        *input = rest;
        format.consume(position(input)?, Type::Signed(Width::Int), false)?;
    } else {
        digits(input)
    }
    Some(())
}

fn parse(format: &str) -> Option<Format> {
    let mut result = Format::default();
    let mut input = format.as_bytes();
    while let Some(percent) = input.iter().position(|b| *b == b'%') {
        input = &input[percent + 1..];
        if let Some(rest) = input.strip_prefix(b"%") {
            input = rest;
            continue;
        }
        let arg = position(&mut input)?;
        while input.first().is_some_and(|c| b"#0- +'I".contains(c)) {
            input = &input[1..]
        }
        size(&mut input, &mut result)?;
        let precise = input.starts_with(b".");
        if precise {
            input = &input[1..];
            size(&mut input, &mut result)?;
        }
        let modifier = ["hh", "ll", "h", "l", "j", "z", "t", "L"]
            .into_iter()
            .find(|m| input.starts_with(m.as_bytes()))
            .unwrap_or("");
        input = &input[modifier.len()..];
        let (&code, rest) = input.split_first()?;
        input = rest;
        let width = match modifier {
            "ll" => Width::LongLong,
            "l" => Width::Long,
            "j" => Width::Max,
            "z" => Width::Size,
            "t" => Width::Diff,
            _ => Width::Int,
        };
        let expected = match code {
            b'd' | b'i' => Type::Signed(width),
            b'u' | b'o' | b'x' | b'X' => Type::Unsigned(width),
            b'c' if modifier.is_empty() => Type::Signed(Width::Int),
            b's' if modifier.is_empty() => Type::Text,
            b'c' | b's' | b'V' => Type::Unknown,
            b'p' | b'n' => Type::Pointer,
            b'a' | b'A' | b'e' | b'E' | b'f' | b'F' | b'g' | b'G' => {
                if modifier == "L" {
                    Type::LongDouble
                } else {
                    Type::Float
                }
            }
            b'm' => continue,
            _ => return None,
        };
        // h and hh operands undergo integer promotion and truncation.
        let expected = if matches!(modifier, "h" | "hh") {
            Type::Unknown
        } else {
            expected
        };
        result.consume(arg, expected, code == b's' && !precise)?;
    }
    Some(result)
}

fn literal<'a>(view: &View<'a>, node: Node<'a>) -> Result<Option<String>> {
    let items = match node.kind() {
        "string_literal" => vec![node],
        "concatenated_string" => view.children(node)?,
        _ => return Ok(None),
    };
    let mut text = String::new();
    for item in items {
        if item.kind() != "string_literal" {
            return Ok(None);
        }
        let Some(content) = view
            .text(item)
            .strip_prefix('"')
            .and_then(|s| s.strip_suffix('"'))
        else {
            return Ok(None);
        };
        view.charge_steps(1 + content.len().div_ceil(32))?;
        // Encoded percent signs, embedded NUL and line splices need a
        // compiler's literal decoder. Never count a partial format.
        if content.as_bytes().windows(2).any(|w| {
            w[0] == b'\\' && matches!(w[1], b'0'..=b'7' | b'x' | b'u' | b'U' | b'\r' | b'\n')
        }) {
            return Ok(None);
        }
        text.push_str(content);
    }
    Ok(Some(text))
}

fn declared(text: &str, pointer: bool) -> Type {
    let text = text.trim().trim_start_matches("std::");
    let ty = match text {
        "int" | "signed" | "signed int" | "short" | "short int" | "char" | "signed char"
        | "bool" => Type::Signed(Width::Int),
        "unsigned" | "unsigned int" => Type::Unsigned(Width::Int),
        "long" | "long int" | "signed long" | "signed long int" => Type::Signed(Width::Long),
        "unsigned long" | "unsigned long int" | "long unsigned int" => Type::Unsigned(Width::Long),
        "long long" | "long long int" | "signed long long" | "signed long long int" => {
            Type::Signed(Width::LongLong)
        }
        "unsigned long long" | "unsigned long long int" | "long long unsigned int" => {
            Type::Unsigned(Width::LongLong)
        }
        "size_t" => Type::Unsigned(Width::Size),
        "ssize_t" => Type::Signed(Width::Size),
        "ptrdiff_t" => Type::Signed(Width::Diff),
        "intmax_t" => Type::Signed(Width::Max),
        "uintmax_t" => Type::Unsigned(Width::Max),
        "float" | "double" => Type::Float,
        "long double" => Type::LongDouble,
        _ => Type::Unknown,
    };
    match (pointer, text, ty) {
        (false, _, ty) => ty,
        (true, "char", _) => Type::Text,
        (true, "void", _) => Type::Pointer,
        (true, _, Type::Unknown) => Type::OpaquePointer,
        _ => Type::Pointer,
    }
}

fn number(text: &str) -> Type {
    let text = text.trim_start_matches(['+', '-']);
    let hex = text.starts_with("0x") || text.starts_with("0X");
    if text.contains('.')
        || (!hex && text.contains(['e', 'E']))
        || (hex && text.contains(['p', 'P']))
    {
        return if text.ends_with(['l', 'L']) {
            Type::LongDouble
        } else {
            Type::Float
        };
    }
    let digits = text.trim_end_matches(['u', 'U', 'l', 'L']);
    let suffix = text[digits.len()..].to_ascii_lowercase();
    let width = match suffix.matches('l').count() {
        2 => Width::LongLong,
        1 => Width::Long,
        _ => Width::Int,
    };
    if suffix.contains('u') {
        Type::Unsigned(width)
    } else if hex || (suffix.is_empty() && digits.parse::<i32>().is_err()) {
        Type::Unknown
    } else {
        Type::Signed(width)
    }
}

fn actual<'a>(view: &View<'a>, node: Node<'a>, types: &Types<'a>) -> Result<Type> {
    let node = view.unparen(node)?;
    let descriptor = |ty: Node<'a>| {
        ty.child_by_field_name("type")
            .map_or(Type::Unknown, |spec| {
                declared(
                    view.text(spec),
                    ty.child_by_field_name("declarator").is_some(),
                )
            })
    };
    Ok(match node.kind() {
        "string_literal" | "concatenated_string" | "raw_string_literal" => Type::Text,
        "char_literal" | "true" | "false" => Type::Signed(Width::Int),
        "number_literal" => number(view.text(node)),
        "sizeof_expression" => Type::Unsigned(Width::Size),
        "pointer_expression" if operator(view, node) == "&" => Type::OpaquePointer,
        "identifier" => types
            .get(view.text(node), node.start_byte())
            .map_or(Type::Unknown, |decl| {
                declared(view.text(decl.spec), decl.pointer)
            }),
        "cast_expression" => node
            .child_by_field_name("type")
            .map_or(Type::Unknown, descriptor),
        "call_expression"
            if node.child_by_field_name("function").is_some_and(|f| {
                f.kind() == "template_function"
                    && f.child_by_field_name("name").is_some_and(|n| {
                        matches!(
                            view.text(n),
                            "static_cast" | "reinterpret_cast" | "const_cast"
                        )
                    })
            }) =>
        {
            node.child_by_field_name("function")
                .and_then(|f| f.child_by_field_name("arguments"))
                .and_then(|args| args.named_child(0))
                .map_or(Type::Unknown, descriptor)
        }
        _ => Type::Unknown,
    })
}

fn compatible(expected: Type, actual: Type) -> bool {
    use Type::*;
    // The widths of size_t, ptrdiff_t and intmax_t depend on the target.
    expected == Unknown
        || actual == Unknown
        || expected == actual
        || matches!(
            (expected, actual),
            (Pointer, Text | OpaquePointer)
                | (Text, OpaquePointer)
                | (Signed(Width::Size | Width::Diff | Width::Max), Signed(_))
                | (Signed(_), Signed(Width::Size | Width::Diff | Width::Max))
                | (
                    Unsigned(Width::Size | Width::Diff | Width::Max),
                    Unsigned(_)
                )
                | (
                    Unsigned(_),
                    Unsigned(Width::Size | Width::Diff | Width::Max)
                )
        )
}

/// Return the unbounded string operands for the buffer-use check. Reuse one
/// parse for the arity, type and termination observations.
pub(crate) fn inspect<'a>(
    view: &View<'a>,
    call: Node<'a>,
    name: &str,
    args: &[Node<'a>],
    types: &Types<'a>,
    sites: &mut Vec<Site>,
) -> Result<Vec<Node<'a>>> {
    let index = match name {
        "printf" | "log" | "log_error" | "log_info" | "LOG" | "LOG_ERROR" | "LOG_INFO" => 0,
        "fprintf" | "sprintf" | "dprintf" | "syslog" => 1,
        "snprintf" => 2,
        "ngx_log_error" | "ngx_log_error_core" => 3,
        _ => return Ok(Vec::new()),
    };
    let Some(&format) = args.get(index) else {
        return Ok(Vec::new());
    };
    let Some(text) = literal(view, view.unparen(format)?)? else {
        return Ok(Vec::new());
    };
    ensure!(
        text.bytes().filter(|&b| b == b'%').take(16_385).count() <= 16_384,
        "Literal format exceeds 16384 percent signs"
    );
    let Some(parsed) = parse(&text) else {
        return Ok(Vec::new());
    };
    let supplied = &args[index + 1..];
    if supplied
        .iter()
        .any(|arg| arg.kind() == "parameter_pack_expansion")
    {
        return Ok(Vec::new());
    }
    let changed = view.changed(call.byte_range());
    if changed && parsed.slots != supplied.len() {
        let mut site = Site::new(Signal::FormatCount, call);
        site.observation = Observation::Slots {
            expected: parsed.slots,
            supplied: supplied.len(),
        };
        sites.push(site);
    }
    let mut strings = Vec::new();
    let mut mismatch = false;
    for operand in parsed.operands {
        view.charge()?;
        let Some(&arg) = supplied.get(operand.index) else {
            continue;
        };
        if operand.unbounded {
            strings.push(arg)
        }
        if changed && !mismatch {
            let observed = actual(view, arg, types)?;
            if !compatible(operand.expected, observed) {
                let mut site = Site::new(Signal::FormatType, call);
                site.observation = Observation::Conversion {
                    argument: operand.index + 1,
                    expected: operand.expected.description(),
                    observed: observed.description(),
                };
                sites.push(site);
                mismatch = true;
            }
        }
    }
    Ok(strings)
}
