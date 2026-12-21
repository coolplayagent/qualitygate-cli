//! Identical Shell inputs for the in-process and CLI performance measurements.
use std::fmt::Write;

pub const COUNT: usize = 64;
pub const LINE: usize = 81;

pub fn source(failing: bool) -> String {
    let mut shell = String::new();
    for n in 0..LINE - 1 {
        writeln!(shell, r#"printf '%s\n' "$path/{n}" >> "$out""#).unwrap();
    }
    shell.push_str(if failing {
        "eval \"$script\"\n"
    } else {
        "read \"$script\"\n"
    });
    shell
}
