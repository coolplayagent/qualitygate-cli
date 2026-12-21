use super::*;

#[test]
fn test_state_requires_a_previous_mutation_and_an_observable_use() {
    for (src, n) in [
        ("int g; TEST(S,A){g=1;} TEST(S,B){read(g);}", 1),
        ("int g; TEST(S,A){g=1;} TEST(S,B){g=0; read(g);}", 0),
        ("int g=0; TEST(S,A){++g; g=0;} TEST(S,B){read(g);}", 0),
        ("int g; TEST(S,A){++g;} TEST(S,B){g=g+1;}", 1),
        ("int g; TEST(S,A){++g;} TEST(S,B){int g=1; read(g);}", 0),
        ("const int g=1; TEST(S,A){use(g);} TEST(S,B){read(g);}", 0),
        ("int g; void f(){g=1;} TEST(S,A){use(g);}", 0),
        ("int g; TEST(S,A){g=1;} TEST(S,B){use(other.g);}", 0),
        (
            "Collection items; TEST(S,A){items.push_back(2);} TEST(S,B){use(items.size());}",
            1,
        ),
        (
            "Collection items; TEST(S,A){items.push_back(2); items.clear();} TEST(S,B){use(items);}",
            0,
        ),
        (
            "struct S {int n;}; TEST_F(S,A){++n;} TEST_F(S,B){use(n);}",
            0,
        ),
        (
            "struct S {static int n;}; TEST_F(S,A){++n;} TEST_F(S,B){use(this->n);}",
            1,
        ),
        (
            "class S {static int n; void TearDown(){n=1;} }; TEST_F(S,A){++n;} TEST_F(S,B){use(n);}",
            0,
        ),
        (
            "class S {static int n;}; TEST_F(S,A){++n;} TEST_F(Other,B){use(n);}",
            0,
        ),
    ] {
        check(TESTS, "test.cc", None, src, n);
    }
    check(
        TESTS,
        "test.c",
        None,
        "int g; TEST(S,A){g=1;} TEST(S,B){read(g);}",
        0,
    );
}

#[test]
fn local_scopes_and_conditional_resets_leave_later_reads_visible() {
    for (second, expected) in [
        ("{int g=0; use(g);} use(g);", 1),
        ("for (int g=0; g < n; ++g) use(g); use(g);", 1),
        ("int g=0; {int g=1; use(g);} use(g);", 0),
        ("if(ok) g=0; use(g);", 1),
        ("if(ok) {g=0;} use(g);", 1),
        ("{ g=0; } use(g);", 0),
        ("if(ok) g=0; g=0; use(g);", 0),
    ] {
        let source = format!("int g; TEST(S,A){{g=1;}} TEST(S,B){{{second}}}");
        check(TESTS, "isolation.cc", None, &source, expected);
    }
    for (initial, mutation, expected) in [
        ("int g;", "++g; g=0;", 0),
        ("int g;", "++g; if(ok) g=0;", 1),
        ("bool g;", "g=true; g=false;", 0),
        ("int *g;", "g=ptr; g=nullptr;", 0),
        ("int g=5;", "g=0;", 1),
        ("List g;", "g.push_back(42); if(ok) g.clear();", 1),
        ("List g;", "g.push_back(42); g.clear();", 0),
        ("List g;", "g.push_back(42); use(g.clear);", 1),
    ] {
        let source = format!("{initial} TEST(S,A){{{mutation}}} TEST(S,B){{use(g);}}");
        check(TESTS, "isolation.cc", None, &source, expected);
    }
}

#[test]
fn setup_protects_a_reader_and_cleanup_belongs_to_the_writer() {
    for (hooks, writer, reader, expected) in [
        ("struct S { void SetUp(){g=0;} };", "Other", "S", 0),
        ("struct S { void SetUp(){g=0;} };", "S", "Other", 1),
        ("struct S { void TearDown(){g=0;} };", "Other", "S", 1),
        ("struct S { void TearDown(){g=0;} };", "S", "Other", 0),
        ("struct S { void SetUp(){if(ok) g=0;} };", "S", "S", 1),
        ("struct S { void TearDown(){g=0; ++g;} };", "S", "S", 1),
        ("void S::SetUp(){g=0;}", "Other", "S", 0),
        ("void S::TearDown(){g=0;}", "S", "Other", 0),
        ("void SetUp(){g=0;}", "S", "S", 1),
    ] {
        let source =
            format!("int g; {hooks} TEST_F({writer},A){{++g;}} TEST_F({reader},B){{use(g);}}");
        check(TESTS, "fixtures.cc", None, &source, expected);
    }
    check(
        TESTS,
        "fixtures.cc",
        None,
        "struct S {static int g;}; TEST_F(S,A){++g;} TEST_F(S,B){int g=0; use(this->g);}",
        1,
    );
}
