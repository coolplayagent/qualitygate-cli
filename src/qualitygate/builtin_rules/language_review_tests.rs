use super::*;

#[test]
fn go_assertions_require_a_single_rhs_and_switch_defaults_are_local() {
    for (code, count) in [
        ("v := m[\"k\"].(string)", 1),
        ("v, ok := (m[\"k\"].(string))", 0),
        ("v, _ = x.(T)", 0),
        ("var v, ok = x.(T)", 0),
        ("a, b := x.(T), y.(T)", 2),
        ("v, ok := wrap(x.(T))", 1),
        ("if _, ok := x.(T); ok { use(x) }", 0),
        ("switch v := x.(type) { case string: use(v) }", 0),
        ("return x.(string)", 1),
        ("log(\"x.(T)\") // x.(T)\n", 0),
    ] {
        check(
            "go-unchecked-type-assertion",
            "a.go",
            &format!("package p\nfunc f() {{ {code} }}\n"),
            count,
        );
    }
    for (code, count) in [
        ("switch value { case 1: use() }", 1),
        ("switch v.(type) { case X: use() }", 1),
        ("switch { case true: switch v.(type) { default: } }", 1),
        ("switch v:=x.(type) { case X: use(v); default: }", 0),
        ("switch x {default: switch {default:} }", 0),
        ("select {case <-ch: return}", 0),
    ] {
        check(
            "go-switch-missing-default",
            "a.go",
            &format!("package p\nfunc f() {{ {code} }}\n"),
            count,
        );
    }
}

#[test]
fn exports_track_local_declarations_and_header_edits_only() {
    let id = "ts-exported-function-return-type";
    for (source, count) in [
        ("export function f(a) { return a; }", 1),
        ("export default function(x) {return x}", 1),
        ("export default async function fetchAll() {}", 1),
        ("export default (function(x) {return x});", 1),
        ("export const f = (function(x) {return x});", 1),
        ("export declare function f(a:string);", 1),
        ("export declare function f(a:string): string;", 0),
        ("export function f(a:string);", 1),
        ("function f(){}; export default (f);", 1),
        ("function f(){}; export = f;", 1),
        ("export /* split */\nfunction f(){}", 1),
        ("export\n// comment\nfunction f(){}", 1),
        ("export;\nfunction f(){}", 0),
        ("'export'\nfunction f(){}", 0),
        ("export const { x } = function(){};", 0),
        ("function f(){}; export /* marker */ type { f };", 0),
        ("function f(){}; export {type /* marker */ f};", 0),
        ("function f(){}; export {type\n f};", 0),
        ("export const f = wrap((function(x) {return x}));", 0),
        ("export function* values(){yield 1;}", 1),
        ("export const f = function(x) {return x;};", 1),
        ("function f(){} export {f as run}; export default f;", 1),
        ("function f(){} export {f} from './other';", 0),
        ("export class C { constructor() {} f() {} }", 0),
        ("export const f = (x:number) => x;", 0),
        (
            "export function f(): void { work(function (x){return x}); }",
            0,
        ),
        ("function f(){return 1} // export function f() {}", 0),
        ("export const f: () => void = function(){};", 0),
    ] {
        check(id, "file.tsx", source, count);
    }
    check(id, "file.js", "export function f(a) {return a}", 0);
    let declaration = b"export\nconst x =\n  42,\n  f =\n    function() { return x; };\n";
    for (line, count) in [(1, 1), (3, 0), (4, 1), (5, 1)] {
        let result = evaluate(id, &snapshot("bindings.ts", declaration, &[line]));
        assert_eq!(result.diagnostics.len(), count, "line {line}");
        if count > 0 {
            assert_eq!(
                result.diagnostics[0].range.as_ref().unwrap().start_line,
                line
            );
        }
    }
    let source = b"function f(a) {\n // return a\n return a;\n}\nexport {f};\n";
    for (line, count) in [(1, 1), (2, 0), (3, 0), (5, 1)] {
        let result = evaluate(id, &snapshot("example.ts", source, &[line]));
        assert_eq!(result.diagnostics.len(), count);
        if line == 5 {
            let export = &result.diagnostics[0];
            assert_eq!(export.range.as_ref().unwrap().start_line, line);
            assert_eq!(export.evidence["related_line"], 1);
        }
    }
}

#[test]
fn shell_operands_exclude_non_splitting_contexts_and_deferred_programs() {
    let id = "shell-unquoted-variable";
    for (code, n) in [
        ("rm -rf $dir/", 1),
        ("cat < $input >$output", 2),
        ("echo \"$(cat $file)\"", 1),
        ("printf '%s' $@ $1 $*", 3),
        ("rm -rf \"$dir\" \"${dir}/\" ${#arr[@]} ${#arg}", 0),
        ("echo ${root#prefix} ${arg:-word}", 2),
        ("cmd ${options:+\"$options\"}", 0),
        ("cmd ${options:+$options}", 1),
        ("case $dir in $pattern) echo \"$value\";; esac", 0),
        ("for v in $items; do rm -rf $v; done", 1),
        ("for v in $items; do :; done", 0),
        ("x=$v; y=${x}/; local z=$x; K=$x tool", 0),
        ("[[ -f $x ]] && test -f $x", 1),
        ("[ -n $var ]", 1),
        ("echo '$x' \"rm -rf $dir/\" \\$x # rm $dir/", 0),
        ("echo $? $$ $# $- $!", 0),
    ] {
        check(id, "work.sh", code, n)
    }
    for (code, n) in [
        ("'pattern=${var}'", 1),
        ("echo 'pattern=${var}'", 1),
        ("key='pattern=$var'", 1),
        ("echo 'pattern=plain' 'price=$5' '$' '\\$var'", 0),
        (
            "awk '{print $NF}' \"$file\"; trap 'rm $dir' EXIT; sh -c 'echo $v'",
            0,
        ),
        ("echo \"'$x'\" # echo '$x'", 0),
    ] {
        check("shell-single-quoted-variable", "file.bash", code, n);
    }
}

#[test]
fn shell_traps_match_delayed_references_to_a_preceding_local_in_the_same_function() {
    let id = "shell-trap-local-variable";
    for (code, n) in [
        (r#"f(){ local d; trap 'rm -rf "$d"' EXIT; }"#, 1),
        (
            r#"f(){ local -r d=tmp other; builtin trap -- 'rm "${d}"' 0; }"#,
            1,
        ),
        (r#"f(){ local d; trap "echo \$d" EXIT; }"#, 1),
        (r#"f(){ local d; trap "echo $d" EXIT; }"#, 0),
        (r#"f(){ local d; trap 'echo $dir' EXIT; }"#, 0),
        (r#"f(){ local d; trap 'echo \$d' EXIT; }"#, 0),
        (r#"f(){ local d; trap 'echo $d' RETURN; }"#, 0),
        (
            r#"f(){ local d; }; g(){ trap 'echo $d' EXIT; }; trap 'echo $d' EXIT"#,
            0,
        ),
        (r#"f(){ trap 'echo $d' EXIT; local d; }"#, 0),
        (r#"f(){ local d; eval 'trap "echo $d" EXIT'; }"#, 0),
    ] {
        check(id, "script.sh", code, n)
    }
}

#[test]
fn tar_archives_follow_aliases_rebindings_filters_and_actual_member_guards() {
    let id = "py-unsafe-tar-extractall";
    for (code, n) in [
        ("tarfile.open(n).extractall(path)", 1),
        ("with tarfile.open(n) as t:\n    t.extractall(path)", 1),
        (
            "from tarfile import open as unpack\narchive = unpack(n)\ncopy = archive\ncopy.extractall(path)",
            1,
        ),
        (
            "from tarfile import TarFile\nTarFile.open(n).extractall(path)",
            1,
        ),
        (
            "import tarfile as tf\na=tf.open(n)\na.extractall(filter='fully_trusted')",
            1,
        ),
        ("t=tarfile.open(n)\nt.extractall(path,filter='data')", 0),
        (
            "import tarfile as t\nt.open(n).extractall(path, filter=t.data_filter)",
            0,
        ),
        ("def f(tarfile): tarfile.open(n).extractall(path)", 0),
        ("t=tarfile.open(n)\nt=other()\nt.extractall()", 0),
        (
            "other.extractall(path)\n# tarfile.open(n).extractall(path)",
            0,
        ),
        (
            "with tarfile.open(n) as t:\n    validate_members(t.getmembers())\n    t.extractall(path)",
            0,
        ),
        (
            "t=tarfile.open(n)\nvalidate_members(other.getmembers())\nt.extractall()",
            1,
        ),
        (
            "t=tarfile.open(n)\nif ok:\n    validate_members(t)\nt.extractall()",
            1,
        ),
        (
            "t=tarfile.open(n)\nvalid=safe_members(t)\nt.extractall(members=valid)",
            0,
        ),
        (
            "t=tarfile.open(n)\nfor m in t.getmembers():\n    if not safe(m.name):\n        raise ValueError\nt.extractall()",
            0,
        ),
        (
            "t=tarfile.open(n)\nfor m in t.getmembers():\n    print(m)\nt.extractall()",
            1,
        ),
    ] {
        check(id, "archive.py", code, n)
    }
}

#[test]
fn archive_checks_are_member_specific_and_bound_to_the_correct_block() {
    let id = "py-unsafe-tar-extractall";
    for (body, count) in [
        (
            "for m in t.getmembers():\n    if m.size > limit:\n        raise ValueError\nt.extractall()",
            1,
        ),
        (
            "for m in t.getmembers():\n    if '..' in m.name:\n        raise ValueError\nt.extractall()",
            0,
        ),
        (
            "for m in t:\n    if os.path.isabs(m.name):\n        raise ValueError\nt.extractall()",
            0,
        ),
        (
            "for m in t:\n    target=os.path.join(out,m.name)\n    if not is_within_directory(out, target):\n        raise ValueError\nt.extractall(out)",
            0,
        ),
        (
            "for m in t:\n    target=m.name\n    target=other\n    if not is_safe_path(target):\n        raise ValueError\nt.extractall(out)",
            1,
        ),
        (
            "for m in t.getmembers():\n    validate_member(m)\nt.extractall()",
            0,
        ),
        (
            "for m in t.getmembers():\n    validate_member(other)\nt.extractall()",
            1,
        ),
        (
            "for m in t:\n    if not safe(m.name):\n        print(m)\nt.extractall()",
            1,
        ),
        ("safe_members(t)\nt.extractall()", 1),
        ("t.extractall(out, safe_members(t))", 0),
        (
            "t.extractall(out, [m for m in t.getmembers() if is_safe_member(m)])",
            0,
        ),
        (
            "t.extractall(out, [m for m in t.getmembers() if is_safe_member(other)])",
            1,
        ),
        (
            "members=t.getmembers()\nvalidate_members(members)\nt.extractall(out,members=members)",
            0,
        ),
        (
            "members=safe_members(t)\nmembers=other\nt.extractall(out,members=members)",
            1,
        ),
        (
            "validate_members(t)\nt.extractall(out,members=other.getmembers())",
            1,
        ),
        (
            "validate_members(t)\nt=tarfile.open(other)\nt.extractall()",
            1,
        ),
        ("validate_members(t)\nif ok:\n    t.extractall(out)", 0),
        ("t.extractall(out)\nvalidate_members(t)", 1),
        (
            "from tarfile import data_filter as checked\nt.extractall(out,filter=checked)",
            0,
        ),
        ("t.extractall(out,filter=b'data')", 1),
        ("t.extractall(out,filter='tar')", 1),
    ] {
        check(
            id,
            "review.py",
            &format!("import tarfile\nt=tarfile.open(filename)\n{body}\n"),
            count,
        );
    }
    let repeated = format!(
        "t=tarfile.open(n)\n{}\n",
        "t.extractall(path)\n".repeat(700)
    );
    check(id, "many.py", &repeated, 700);
}

#[test]
fn review_batches_keep_path_order_and_refuse_partial_evidence() {
    let id = "go-unchecked-type-assertion";
    let source = b"package p\nfunc f() { _ = m[x].(T) }\n";
    let mut input = snapshot("skipped.go", b"package p\nfunc broken(", &[]);
    for i in (0..24).rev() {
        let path = format!("src/file{i:02}.go");
        let next = snapshot(&path, source, &[2]);
        input.files.extend(next.files);
        input.changes.extend(next.changes);
    }
    let other = snapshot("other.ts", b"invalid(", &[1]);
    input.files.extend(other.files);
    input.changes.extend(other.changes);
    let result = evaluate(id, &input);
    assert_eq!(result.verdict, Some(Verdict::Fail));
    assert_eq!(result.matched_entities, 24);
    assert_eq!(result.diagnostics.len(), 24);
    for (i, d) in result.diagnostics.iter().enumerate() {
        assert_eq!(d.file.as_ref().unwrap(), &format!("src/file{i:02}.go"));
        assert_eq!(d.range.as_ref().unwrap().start_line, 2);
    }
    input
        .changes
        .get_mut("skipped.go")
        .unwrap()
        .added_lines
        .insert(2);
    let failed = evaluate(id, &input);
    assert_eq!(failed.verdict, None);
    assert!(failed.diagnostics.is_empty());
}

#[test]
fn trap_actions_distinguish_declarations_arguments_and_edit_locations() {
    let id = "shell-trap-local-variable";
    let program = b"f() {\n  local dir\n  trap 'rm -r \"$dir\"' EXIT\n  echo done\n}\n";
    for line in 1..=5 {
        let result = evaluate(id, &snapshot("review.sh", program, &[line]));
        if matches!(line, 2 | 3) {
            assert_eq!(result.verdict, Some(Verdict::Fail));
            assert_eq!(
                result.diagnostics[0].range.as_ref().unwrap().start_line,
                line
            );
        } else {
            assert_eq!(result.verdict, Some(Verdict::Pass));
        }
    }
    let two = b"f() {\n  local d\n  trap 'echo $d' EXIT\n  trap 'echo $d' INT\n}\n";
    let result = evaluate(id, &snapshot("review.sh", two, &[2]));
    assert_eq!(result.diagnostics.len(), 2);
    let [a, b] = result.diagnostics.as_slice() else {
        unreachable!()
    };
    assert_ne!(a.fingerprint, b.fingerprint);
    assert_eq!(a.evidence["related_line"], 3);
    assert_eq!(b.evidence["related_line"], 4);
    for (body, count) in [
        ("command trap 'echo $d' INT EXIT", 1),
        ("builtin echo '$d'; command echo $d", 0),
        ("trap", 0),
        ("trap --", 0),
        ("trap '-$d' EXIT", 0),
        ("trap 'echo $d' DEBUG RETURN", 0),
        ("trap 'echo $d' DEBUG EXIT", 1),
        ("trap 'echo $d' EXIT; trap - EXIT", 1),
        ("trap 'echo $done' EXIT", 0),
    ] {
        check(
            id,
            "test.sh",
            &format!("f() {{ local d=tmp; {body}; }}"),
            count,
        );
    }
    for (body, count) in [
        ("builtin trap 'echo $v' EXIT", 0),
        ("command trap 'echo $v' EXIT", 0),
        ("command echo '$v'", 1),
        ("for i in '$v'; do :; done", 0),
    ] {
        check("shell-single-quoted-variable", "test.sh", body, count);
    }
}

#[test]
fn member_filters_and_iteration_paths_preserve_the_checked_value() {
    let id = "py-unsafe-tar-extractall";
    for (guard, count) in [
        ("posixpath.isabs(m.name)", 0),
        ("os.path.commonpath([dest,m.name])!=dest", 0),
        ("m.name.startswith('/')", 0),
        ("not Path(m.name).is_relative_to(dest)", 0),
        ("Path(m.name).is_absolute()", 0),
        ("Path(other).is_absolute()", 1),
        ("m.name.endswith('.txt')", 1),
        ("m.name.startswith(('/', '../'))", 0),
        ("m.name.startswith('README')", 1),
        ("is_safe_path(m.name)", 1),
        ("not os.path.isabs(m.name)", 1),
        ("not Path(m.name).is_absolute()", 1),
        ("Path(m.name).is_relative_to(dest)", 1),
        ("os.path.commonpath([dest,m.name])==dest", 1),
        ("not is_safe_member(m) and strict", 1),
        ("not is_safe_member(m) or m.size > limit", 0),
        ("not is_safe_member(other.m)", 1),
        ("not is_safe_member(m=other)", 1),
        ("is_safe_member(m) is False", 0),
        ("is_safe_member(m) == True", 1),
        ("'..' not in m.name", 1),
        ("'..' in m.name.split('/')", 0),
        ("not str(m.name).startswith(dest + '/')", 0),
    ] {
        let code = format!(
            "t=tarfile.open(n)\nfor m in t:\n    if {guard}:\n        raise ValueError\nt.extractall(out)\n"
        );
        check(id, "a.py", &code, count);
    }
    for (body, count) in [
        (
            "for a,b in t:\n    validate_member(a)\nt.extractall(out)",
            1,
        ),
        (
            "for m in t:\n    break\n    validate_member(m)\nt.extractall(out)",
            1,
        ),
        (
            "for m in t:\n    continue\n    validate_member(m)\nt.extractall(out)",
            1,
        ),
        ("t.extractall(out,members=unknown)", 1),
        (
            "t.extractall(out, [m for m in t if is_safe_member(m) or skip])",
            1,
        ),
        (
            "t.extractall(out, [m for m in t if not is_safe_member(m)])",
            1,
        ),
        ("t.extractall(out, [x for m in t if is_safe_member(m)])", 1),
        (
            "t.extractall(out, [m for m in t if is_safe_member(m) for m in other])",
            1,
        ),
        (
            "t.extractall(out, [m.name for m in t if is_safe_member(m)])",
            1,
        ),
        (
            "t.extractall(out, [m for m in t if '..' not in m.name and m.isfile()])",
            0,
        ),
        (
            "t.extractall(out, [m for m in t if not m.name.startswith('/')])",
            0,
        ),
        (
            "members=t.getmembers()\nfor m in members:\n    validate_member(m)\nt.extractall()",
            0,
        ),
        (
            "members=t.getmembers()\nvalidate_members(members)\nt.extractall()",
            0,
        ),
        (
            "members=t.getmembers()\nt=tarfile.open(other)\nvalidate_members(members)\nt.extractall()",
            1,
        ),
        (
            "members=t.getmembers()\nmembers=other\nvalidate_members(members)\nt.extractall()",
            1,
        ),
        (
            "for m in t:\n    if skip:\n        continue\n    validate_member(m)\nt.extractall()",
            1,
        ),
        ("validate_members(t)\nt.extractall(out,t.getmembers())", 0),
        (
            "validate_members(t)\nt.extractall(path=out,members=None)",
            0,
        ),
        (
            "t.extractall(path=out,members=(m for m in t if is_safe_path(m.name)))",
            0,
        ),
    ] {
        check(id, "a.py", &format!("t=tarfile.open(n)\n{body}\n"), count);
    }
}

#[test]
fn deferred_shell_programs_must_be_the_first_use_of_the_same_binding() {
    for (code, count) in [
        (r#"grl='git log $rev'; n=$(eval "$grl" | wc -l)"#, 0),
        (r#"grl='git log $rev'; command -- eval "${grl}""#, 0),
        (
            r#"cleanup='rm -rf "$dir"'; builtin trap "$cleanup" EXIT"#,
            0,
        ),
        (r#"cmd='run $file'; echo "$cmd"; eval "$cmd""#, 1),
        (r#"cmd='run $file'; cmd=other; eval "$cmd""#, 1),
        (r#"cmd='run $file'; eval "${cmd:-fallback}""#, 1),
        (r#"cmd='run $file'; eval "echo $cmd""#, 1),
        (r#"cmd='run $file'; f(){ eval "$cmd"; }"#, 1),
        (r#"cmd='run $file'; echo "$cmd""#, 1),
        (r#"command -p -- trap 'echo "$dir"' EXIT"#, 0),
    ] {
        check("shell-single-quoted-variable", "commands.sh", code, count);
    }
    for (code, count) in [
        (r#"command -p -- trap 'rm "$dir"' EXIT"#, 1),
        (r#"builtin -- trap 'rm "$dir"' EXIT"#, 1),
        (r#"'trap' 'rm "$dir"' 'EXIT'"#, 1),
        (r#"trap 'rm "$dir"' "RETURN""#, 0),
        (r#"command -v trap 'rm "$dir"' EXIT"#, 0),
    ] {
        check(
            "shell-trap-local-variable",
            "commands.sh",
            &format!("f() {{ local dir; {code}; }}"),
            count,
        );
    }
}
