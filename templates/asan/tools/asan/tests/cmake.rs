//! Run explicitly with the reference C/C++ toolchain on PATH.
use serde_json::{Value, json};
use std::{
    fs,
    process::{Command, Output},
};

#[test]
#[ignore = "requires Linux, CMake/CTest >= 3.29, Ninja, Clang and the ASan runtime"]
fn native_suite_tracks_actual_compilation_execution_and_failures() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    assert!(
        Command::new("git")
            .args(["init", "-q"])
            .current_dir(root)
            .status()
            .unwrap()
            .success()
    );
    fs::create_dir_all(root.join("tools/asan")).unwrap();
    let project = "cmake_minimum_required(VERSION 3.29)\nproject(sample LANGUAGES CXX)\nenable_testing()\nadd_executable(native owner.cpp reader.cpp)\nadd_test(NAME memory COMMAND native)\n";
    fs::write(root.join("CMakeLists.txt"), project).unwrap();
    fs::write(
        root.join("tools/asan/suites.json"),
        include_str!("../suites.json"),
    )
    .unwrap();
    fs::write(
        root.join("reader.cpp"),
        "int read_value(int *value) {return *value;}",
    )
    .unwrap();
    let run = |source: &str| -> Output {
        fs::write(root.join("owner.cpp"), source).unwrap();
        Command::new(env!("CARGO_BIN_EXE_asan-check"))
            .current_dir(root)
            .args(["--suite", "native"])
            .output()
            .unwrap()
    };
    let clean = "int read_value(int*); int main(){int *p=new int(0); int r=read_value(p); delete p; return r;}";
    for (source, code, rule) in [
        (clean, 0, None),
        (
            "int read_value(int*); int main(){int *p=new int(0); delete p; return read_value(p);}",
            10,
            Some("asan"),
        ),
        ("int main(){return 1;}", 10, Some("test-failure")),
    ] {
        let output = run(source);
        assert_eq!(
            output.status.code(),
            Some(code),
            "{}",
            String::from_utf8_lossy(&output.stderr)
        );
        let report: Value = serde_json::from_slice(&output.stdout).unwrap();
        assert_eq!(report["tests"]["executed"], json!(1));
        assert_eq!(report["issues"][0]["rule"].as_str(), rule);
    }
    // CTest can report success even when ASan made the program exit nonzero.
    // An ordinary expected failure must still work. Exercise both sides of the
    // observation limit with the same declared test and executable.
    let noisy = |count, body| {
        format!(
            "#include <cstdio>\nint read_value(int*); int main(){{fputs(\"started\\n\",stderr);static char noise[{count}];for(auto &c:noise)c='x';fwrite(noise,1,sizeof noise,stderr);fputc(10,stderr);{body}}}"
        )
    };
    for property in ["WILL_FAIL TRUE", "PASS_REGULAR_EXPRESSION started"] {
        fs::write(
            root.join("CMakeLists.txt"),
            format!("{project}set_tests_properties(memory PROPERTIES {property})\n"),
        )
        .unwrap();
        let expected_failure = run(&noisy(48_000, "return 1;"));
        assert_eq!(expected_failure.status.code(), Some(0), "{property}");
        let failure = run(&noisy(
            48_000,
            "int *p=new int(0); delete p; return read_value(p);",
        ));
        assert_eq!(failure.status.code(), Some(10), "{property}");
        let report: Value = serde_json::from_slice(&failure.stdout).unwrap();
        assert_eq!(report["issues"][0]["rule"], "asan");
        assert_eq!(report["tests"]["failures"], 1);
        let truncated = run(&noisy(1_120_000, "return 1;"));
        assert_eq!(truncated.status.code(), Some(2), "{property}");
        assert!(truncated.stdout.is_empty());
    }
    fs::write(root.join("CMakeLists.txt"), project).unwrap();
    fs::write(
        root.join("tools/asan/suites.json"),
        r#"{"native":{"objects":["unverified.o"],"tests":{"memory":"native"}}}"#,
    )
    .unwrap();
    assert_eq!(run(clean).status.code(), Some(2));
}
