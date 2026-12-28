use slopjeger_core::config::{Overrides, Settings};
use slopjeger_core::diagnostic::Report;
use slopjeger_core::engine::{scan, ScanOptions};
use slopjeger_core::rules;
use slopjeger_core::source::{FilesystemSnapshot, MemorySnapshot};
use std::path::PathBuf;

fn run(id: &str, text: &str) -> Report {
    let source =
        MemorySnapshot::new([(PathBuf::from("fixture.cpp"), text.as_bytes().to_vec())]).unwrap();
    let settings = Settings::new(
        "",
        "",
        Overrides {
            only: vec![id.into()],
            ..Overrides::default()
        },
    )
    .unwrap();
    scan(&source, &settings, ScanOptions::default())
}

struct Cases<'a> {
    id: &'static str,
    positive: &'a [&'a str],
    negative: &'a [&'a str],
    unknown: &'a [(&'a str, Option<&'a str>)],
}

fn check(cases: Cases<'_>) {
    let rule = rules::get(cases.id).unwrap();
    for text in cases.positive {
        let report = run(cases.id, text);
        assert_eq!(report.summary.exit_code, 0, "{text}");
        assert_eq!(
            report.findings.len(),
            1,
            "{text}: {:?}",
            report.coverage.issues
        );
        let finding = &report.findings[0];
        assert_eq!(finding.rule_id, cases.id, "{text}");
        assert_eq!(finding.rule_version, rule.version, "{text}");
        assert_eq!(finding.evidence, rule.evidence, "{text}");
        assert_eq!(finding.confidence, "high", "{text}");
        assert!(!finding.blocking, "{text}");
        assert_eq!(finding.path, "fixture.cpp", "{text}");
        assert!(
            finding.range.start_byte < finding.range.end_byte
                && finding.range.end_byte <= text.len(),
            "{text}"
        );
    }
    for text in cases.negative {
        let report = run(cases.id, text);
        assert!(report.findings.is_empty(), "{text}");
        assert!(
            report.coverage.complete,
            "{text}: {:?}",
            report.coverage.issues
        );
    }
    for (text, reason) in cases.unknown {
        let report = run(cases.id, text);
        assert!(report.findings.is_empty(), "{text}");
        if let Some(reason) = reason {
            assert!(
                report
                    .coverage
                    .issues
                    .iter()
                    .any(|issue| issue.reason == *reason),
                "{text}: {:?}",
                report.coverage.issues
            );
        }
    }
}

#[test]
fn branch_clone_cases() {
    check(Cases {
        id: "bug.branch-clone",
        positive: &[
            "int f(bool b){if(b){return 2;}else{return 2;}}",
            "void f(bool b){if(b) g(); else g();}",
            "void f(){if(next()) {g(1); /* explanation */} else { g(1); }}",
            "void f(){if constexpr (true) {g();} else {g();}}",
            "template<class T> void f(T t){if(t){t.act();}else{t.act();}}",
        ],
        negative: &[
            "int f(bool b){if(b){return 2;}else{return 3;}}",
            "void f(bool b){if(b) first(); else second();}",
            "void f(bool b){if(b){g();} else if(!b){g();}}",
            "void f(bool b){if(b){g(\"a b\");} else {g(\"a  b\");}}",
            "void f(bool b){if(b){g();} else g();}",
        ],
        unknown: &[
            (
                "#if MODE\nvoid f(bool b){if(b) g(); else g();}\n#endif\n",
                Some("conditional_source"),
            ),
            (
                "void f(bool b){if(b) {g(;} else {g(;}}",
                Some("parse_error"),
            ),
            ("#define BODY if(b) g(); else g()\nvoid f(){BODY;}\n", None),
        ],
    });
}

#[test]
fn empty_catch_cases() {
    check(Cases {
        id: "bug.empty-catch",
        positive: &[
            "void f(){try {g();} catch(...) {}}",
            "void f(){try {g();} catch(int) { }}",
            "void f(){try {g();} catch(const int& e) {\r\n}}",
            "void f(){try {g();} catch(int) {recover();} catch(...) {}}",
            "void f(){auto g = []{try {h();} catch(int&) {}};}",
        ],
        negative: &[
            "void f(){try {g();} catch(...) {throw;}}",
            "void f(){try {g();} catch(...) {return;}}",
            "void f(){try {g();} catch(...) {recover();}}",
            "void f(){try {g();} catch(...) { /* best effort */ }}",
            "void f(){try {g();} catch(...) /* acceptable */ {}}",
        ],
        unknown: &[
            ("void f(){try {g();} catch (...) {", Some("parse_error")),
            (
                "#if MODE\nvoid f(){try {g();} catch(...) {}}\n#endif\n",
                Some("conditional_source"),
            ),
            (
                "#define CLEANUP try {g();} catch(...) {}\nvoid f(){CLEANUP;}\n",
                None,
            ),
        ],
    });
}

#[test]
fn chained_comparison_cases() {
    check(Cases {
        id: "bug.chained-comparison",
        positive: &[
            "bool f(int a,int b,int c){return a < b < c;}",
            "bool f(){return 5 > 3 >= 1;}",
            "bool f(){return 1 <= 2 < 3;}",
            "bool f(){return 1 < 2 < 3 < 4;}",
            "bool f(){return (1 < 2 < 3) && true;}",
        ],
        negative: &[
            "bool f(){return 1 < 2 && 2 < 3;}",
            "bool f(){return (1 < 2) < 3;}",
            "bool f(){return 1 < (2 < 3);}",
            "bool f(){return 1 < 2 == true;}",
            "template<int N> struct Item {}; Item<1> x;",
        ],
        unknown: &[
            ("bool f(){return 1<2<;}", Some("parse_error")),
            (
                "#if MODE\nbool f(){return 1 < 2 < 3;}\n#endif\n",
                Some("conditional_source"),
            ),
            (
                "#define COMPARE(a,b,c) a < b < c\nbool f(){return COMPARE(1,2,3);}",
                None,
            ),
        ],
    });
}

#[test]
fn redundant_return_cases() {
    check(Cases {
        id: "simplify.redundant-return",
        positive: &[
            "void f(){return;}",
            "inline void f(){g();return;}",
            "void N::f() noexcept {return;}",
            "struct A { void f() const { return; } };",
            "static void f(bool b){if(b) g(); return; /* end */}",
        ],
        negative: &[
            "void f(bool b){if(b) return; g();}",
            "auto f() -> void {return;}",
            "void f(){auto thunk = []{return;};}",
            "void f(){goto done; done: return;}",
            "template<class T> void f(T t){return;}",
        ],
        unknown: &[
            ("void f(){return", Some("parse_error")),
            (
                "void f(){\n#if MODE\ng();\n#endif\nreturn;}",
                Some("conditional_source"),
            ),
            ("#define RET return\nvoid f(){RET;}", None),
        ],
    });
}

#[test]
fn trivial_assertion_cases() {
    const TRUE: &str = "#include <gtest/gtest.h>\nTEST(A, B) { ASSERT_TRUE(true); }";
    check(Cases {
        id: "tests.trivial-assertion",
        positive: &[
            TRUE,
            "#include <gtest/gtest.h>\nTEST_F(A, B) { EXPECT_FALSE(false); }",
            "#include \"gtest/gtest.h\"\nTEST(A, B) { EXPECT_EQ(42, 42); }",
            "#include <gtest/gtest.h>\nTEST_P(A, B) { EXPECT_TRUE((0 == 0)); }",
            "#include <gtest/gtest.h>\nTYPED_TEST(A, B) { ASSERT_EQ(false, false); }",
        ],
        negative: &[
            "#include <gtest/gtest.h>\nTEST(A, B) { ASSERT_TRUE(result()); }",
            "#include <gtest/gtest.h>\nTEST(A, B) { EXPECT_EQ(x, x); }",
            "#include <gtest/gtest.h>\nTEST(A, B) { ASSERT_FALSE(true); }",
            "#include <gtest/gtest.h>\nTEST(A, B) { EXPECT_EQ(00, 00); }",
            "#include <gtest/gtest.h>\nTEST(A, B) { []{EXPECT_TRUE(true);}(); }",
            "#include <gtest/gtest.h>\n#undef EXPECT_TRUE/* local helper */\nvoid EXPECT_TRUE(bool);\nTEST(A, B) { EXPECT_TRUE(true); }",
            "#include <gtest/gtest.h>\n# undef /* local helper */ EXPECT_TRUE// override\nvoid EXPECT_TRUE(bool);\nTEST(A, B) { EXPECT_TRUE(true); }",
        ],
        unknown: &[
            ("TEST(A, B) { EXPECT_TRUE(true); }", None),
            ("TEST(A, B) { EXPECT_TRUE(true); }\n#include <gtest/gtest.h>\n", None),
            ("#include <gtest/gtest.h>\n#define EXPECT_TRUE(x) whatever(x)\nTEST(A, B) { EXPECT_TRUE(true); }", None),
            ("#include <gtest/gtest.h>\n#if MODE\nTEST(A, B) { EXPECT_TRUE(true); }\n#endif", Some("conditional_source")),
            ("#include <gtest/gtest.h>\nvoid f(){EXPECT_TRUE(true);}", None),
        ],
    });
}

#[test]
fn parser_recovery_preserves_an_unrelated_sibling() {
    let report = run(
        "bug.branch-clone",
        "void bad(){ int x = ; }\nvoid f(){if(c) g(); else g();}",
    );
    assert_eq!(report.coverage.partial_files, 1);
    assert_eq!(report.findings.len(), 1);
    assert_eq!(report.findings[0].range.start.line, 2);
}

#[test]
fn memory_and_filesystem_reports_agree_on_original_coordinates() {
    let fixture = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../slopjeger-cli/tests/fixtures/branch-clone"
    );
    let disk = FilesystemSnapshot::new(&PathBuf::from(fixture)).unwrap();
    let bytes = include_bytes!("../../slopjeger-cli/tests/fixtures/branch-clone/main.cpp");
    let memory = MemorySnapshot::new([(PathBuf::from("main.cpp"), bytes.to_vec())]).unwrap();
    let settings = Settings::new("", "", Overrides::default()).unwrap();
    let disk = scan(&disk, &settings, ScanOptions::default());
    let memory = scan(&memory, &settings, ScanOptions::default());
    assert_eq!(
        serde_json::to_value(&disk).unwrap(),
        serde_json::to_value(&memory).unwrap()
    );
    let finding = &disk.findings[0];
    assert_eq!(finding.range.start_byte, 30);
    assert_eq!(finding.range.start.line, 2);
    assert_eq!(finding.range.start.column, 5);
    assert_eq!(finding.related_locations.len(), 2);
}

#[test]
fn unicode_crlf_and_tab_columns_preserve_original_byte_ranges() {
    let text = "\u{feff}void f(){\r\n\t/* 🦀ø */ if (b) g(); else g();\r\n}\r\n";
    let report = run("bug.branch-clone", text);
    let finding = &report.findings[0];
    assert_eq!(
        &text[finding.range.start_byte..finding.range.end_byte],
        "if (b) g(); else g();"
    );
    assert_eq!(finding.range.start.line, 2);
    assert_eq!(finding.range.start.column, 11);
    let locations = &finding.related_locations;
    assert_eq!(locations[0].range.start.column, 18);
    assert_eq!(locations[1].range.start.column, 28);
}
