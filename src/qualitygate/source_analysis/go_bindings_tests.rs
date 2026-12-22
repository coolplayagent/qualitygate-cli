use super::*;

#[test]
fn filtered_go_nodes_preserve_package_and_sleep_evidence_for_every_changed_line() {
    use crate::source_analysis::syntax::review;
    use std::time::{Duration, Instant};

    for source in [
        r#"package example
import proc "os"
import mem "unsafe"
import clock "time"
var p mem.Pointer
func direct() { (proc.Exit)(1); clock.Sleep(2); _ = mem.Sizeof(p) }
func params(proc T, clock ...T) { proc.Exit(0); clock.Sleep(0) }
func inner(v any) {
if proc := v; ok { proc.Exit(0) }
switch clock := v.(type) { case T: clock.Sleep(0) }
for _, mem := range values { _ = mem.Sizeof(v) }
select { case proc := <-ch: proc.Exit(0) }
var mem T; _ = mem.Sizeof(v)
}
"#,
        r#"package example
import . "os"
import . "unsafe"
import . "time"
type P = Pointer
func direct() { Exit(1); Sleep(2); _ = Sizeof(0) }
func inner() { type Pointer T; var a Pointer; const Exit = c; Exit(0); _ = a }
func sleep() {}
func local() { sleep(); Sleep := run; Sleep(0) }
"#,
    ] {
        let deadline = Instant::now() + Duration::from_secs(5);
        let bytes = source.as_bytes();
        let tree = review::parse(bytes, "go", "scope.go", deadline).unwrap();
        for row in 1..=source.lines().count() {
            let rows = BTreeSet::from([row]);
            let positions = |kinds: &[&str]| {
                let view = View::for_kinds(&tree, bytes, &rows, deadline, 0, kinds).unwrap();
                let go = Go::new(&view).unwrap();
                (go.exits, go.unsafe_uses, sleep_calls(&view).unwrap())
            };
            assert_eq!(positions(Go::KINDS), positions(&[]), "row {row}");
        }
    }
}

#[test]
fn go_import_literal_decoding_preserves_actual_package_identity() {
    for literal in [
        r#""os""#,
        r#""\x6fs""#,
        r#""\u006fs""#,
        r#""\U0000006fs""#,
        r#""\157s""#,
        "`o\rs`",
    ] {
        assert_eq!(import_path(literal).as_deref(), Some("os"), "{literal}");
    }
    assert_eq!(
        import_path(r#""\a\b\f\n\r\t\v\\\"""#).unwrap(),
        "\x07\x08\x0c\n\r\t\x0b\\\""
    );
    for invalid in [
        "os",
        r#""\q""#,
        r#""\x0""#,
        r#""\uD800""#,
        r#""\U00110000""#,
        r#""\xZZ""#,
    ] {
        assert!(import_path(invalid).is_none(), "{invalid}");
    }
}
