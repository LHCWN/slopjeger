use slopjeger_core::frontend::preprocess::{
    ArmOutcome, Context, CoverageReason, Limits, MacroOrigin, Preprocessor, SourceSpan,
    TranslationUnit,
};
use slopjeger_core::source::{Exclusions, FilesystemSnapshot, MemorySnapshot, Snapshot};
use std::collections::HashSet;
use std::ops::Range;
use std::path::Path;

const API: &str = include_str!("fixtures/preprocess/include/api.hpp");
const BRIDGE: &str = include_str!("fixtures/preprocess/include/bridge.hpp");
const FIRST: &str = include_str!("fixtures/preprocess/first.cpp");
const SECOND: &str = include_str!("fixtures/preprocess/second.cpp");

fn extensions() -> Vec<String> {
    ["cpp", "hpp"].map(str::to_owned).to_vec()
}

fn context(roots: &[&str], defines: &[&str]) -> Context {
    Context::new(
        &roots.iter().copied().map(Into::into).collect::<Vec<_>>(),
        &defines.iter().copied().map(Into::into).collect::<Vec<_>>(),
    )
    .unwrap()
}

fn memory(inputs: &[(&str, &str)]) -> MemorySnapshot {
    MemorySnapshot::new(
        inputs
            .iter()
            .map(|(path, text)| ((*path).into(), text.as_bytes().to_vec())),
    )
    .unwrap()
}

fn run(snapshot: &dyn Snapshot, entry: &str, context: &Context, limits: Limits) -> TranslationUnit {
    let inventory = snapshot
        .inventory(&Exclusions::default(), &extensions())
        .unwrap();
    Preprocessor::new(snapshot, &inventory).run(Path::new(entry), context, limits)
}

fn span(text: &str, needle: &str) -> Range<usize> {
    let start = text
        .find(needle)
        .unwrap_or_else(|| panic!("missing {needle:?} in {text:?}"));
    start..start + needle.len()
}

fn assert_span(origin: &SourceSpan, path: &str, text: &str, needle: &str) {
    assert_eq!(&*origin.path, Path::new(path));
    assert_eq!(origin.bytes, span(text, needle));
}

fn assert_complete(unit: &TranslationUnit) {
    assert!(unit.is_complete(), "{:?}", unit.coverage_gap());
    assert!(
        !unit.parse().unwrap().root_node().has_error(),
        "{}",
        unit.text()
    );
}

#[test]
fn separates_header_definitions_and_preserves_macro_witnesses() {
    let snapshot = memory(&[
        ("first.cpp", FIRST),
        ("second.cpp", SECOND),
        ("include/api.hpp", API),
        ("include/bridge.hpp", BRIDGE),
    ]);
    let inventory = snapshot
        .inventory(&Exclusions::default(), &extensions())
        .unwrap();
    let frontend = Preprocessor::new(&snapshot, &inventory);
    let enabled = context(&["include"], &["FEATURE=1"]);
    let disabled = context(&["include"], &["FEATURE=0"]);
    let first = frontend.run(Path::new("first.cpp"), &enabled, Limits::default());
    let second = frontend.run(Path::new("second.cpp"), &disabled, Limits::default());
    let same = frontend.run(Path::new("second.cpp"), &enabled, Limits::default());

    for (unit, declaration) in [
        (&first, "Result open(Path const&, int = 0);"),
        (&second, "Optional open(Path const&, int = 0);"),
        (&same, "Result open(Path const&, int = 0);"),
    ] {
        assert_complete(unit);
        assert_eq!(unit.stats.expansions, 1);
        assert_eq!(unit.stats.file_visits, 3);
        let source = unit
            .origin(span(unit.text(), declaration))
            .unwrap()
            .spelling
            .unwrap();
        assert_span(&source, "include/api.hpp", API, declaration);

        let origin = unit.origin(span(unit.text(), "io::open(path)")).unwrap();
        assert!(origin.spelling.is_none());
        let expansion = origin.expansion.unwrap();
        assert_eq!(expansion.name, "OPEN");
        assert_span(
            &expansion.invocation,
            "include/bridge.hpp",
            BRIDGE,
            "OPEN(path)",
        );
        assert_span(
            expansion.replacement.as_ref().unwrap(),
            "include/api.hpp",
            API,
            "io::open(x)",
        );

        let prefix = unit.origin(span(unit.text(), "io::open(")).unwrap();
        assert_eq!(prefix.expansion.as_ref(), Some(&expansion));
        assert_span(
            &prefix.spelling.unwrap(),
            "include/api.hpp",
            API,
            "io::open(",
        );
        let argument = unit.origin(span(unit.text(), "(path)")).unwrap();
        assert!(argument.spelling.is_none());
        let argument_start = span(unit.text(), "(path)").start + 1;
        let spelling = unit
            .origin(argument_start..argument_start + 4)
            .unwrap()
            .spelling
            .unwrap();
        let invocation_start = span(BRIDGE, "OPEN(path)").start + "OPEN(".len();
        assert_eq!(&*spelling.path, Path::new("include/bridge.hpp"));
        assert_eq!(spelling.bytes, invocation_start..invocation_start + 4);
    }
    assert!(!first.text().contains("Optional open"));
    assert!(!second.text().contains("Result open"));
    assert_eq!(first.includes.len(), 3);
    assert_eq!(second.includes.len(), 2);
    assert_span(
        &first.includes[0].literal,
        "first.cpp",
        FIRST,
        "<bridge.hpp>",
    );
    assert_eq!(first.includes[0].target, Path::new("include/bridge.hpp"));
    assert_eq!(first.includes[1].target, Path::new("include/api.hpp"));
    assert_ne!(first.includes[0].literal, first.includes[2].literal);

    for (unit, expected) in [(&first, ArmOutcome::Taken), (&second, ArmOutcome::Skipped)] {
        let arm = unit
            .arms
            .iter()
            .find(|arm| arm.consulted == Some(("FEATURE".into(), MacroOrigin::Configured)))
            .unwrap();
        assert_eq!(arm.outcome, expected);
        assert_span(&arm.directive, "include/api.hpp", API, "#if FEATURE");
    }

    // Repeated observations can use original origins as keys, with the
    // selected declaration as separate context-sensitive evidence.
    let witnesses: HashSet<_> = [
        (&first, "Result open"),
        (&same, "Result open"),
        (&second, "Optional open"),
    ]
    .into_iter()
    .map(|(unit, selected)| {
        let call = unit.origin(span(unit.text(), "io::open(path)")).unwrap();
        let declaration = unit.origin(span(unit.text(), selected)).unwrap();
        (call, declaration)
    })
    .collect();
    assert_eq!(witnesses.len(), 2);
}

#[test]
fn filesystem_and_memory_have_identical_origins() {
    let fs = FilesystemSnapshot::new(
        &Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/preprocess"),
    )
    .unwrap();
    let memory = memory(&[
        ("first.cpp", FIRST),
        ("include/api.hpp", API),
        ("include/bridge.hpp", BRIDGE),
    ]);
    let context = context(&["include"], &["FEATURE"]);
    let a = run(&fs, "first.cpp", &context, Limits::default());
    let b = run(&memory, "first.cpp", &context, Limits::default());
    assert_complete(&a);
    assert_complete(&b);
    assert_eq!(a.text(), b.text());
    assert_eq!(a.includes, b.includes);
    assert_eq!(a.arms, b.arms);
    assert_eq!(a.stats, b.stats);
    let call = span(a.text(), "io::open(path)");
    assert_eq!(a.origin(call.clone()), b.origin(call));
}

#[test]
fn snapshot_search_is_ordered_and_does_not_reuse_a_previous_header() {
    let caller = "#include \"choice.hpp\"\n#include <choice.hpp>\n";
    let files = [
        ("app/main.cpp", caller),
        ("app/choice.hpp", "struct Local {};"),
        ("early/choice.hpp", "struct Early {};"),
        ("late/choice.hpp", "struct Late {};"),
    ];
    let base = memory(&files);
    let context = context(&["early", "late"], &[]);
    let unit = run(&base, "app/main.cpp", &context, Limits::default());
    assert_complete(&unit);
    assert_eq!(unit.text(), "struct Local {};\nstruct Early {};\n");
    assert_eq!(
        unit.includes
            .iter()
            .map(|site| site.target.as_path())
            .collect::<Vec<_>>(),
        [Path::new("app/choice.hpp"), Path::new("early/choice.hpp")]
    );

    let inventory = base
        .inventory(
            &Exclusions::new(&["early/**".into()]).unwrap(),
            &extensions(),
        )
        .unwrap();
    let excluded = Preprocessor::new(&base, &inventory).run(
        Path::new("app/main.cpp"),
        &context,
        Limits::default(),
    );
    assert_complete(&excluded);
    assert!(excluded.text().contains("Late"));

    let head = memory(&files[..2]);
    let missing = run(&head, "app/main.cpp", &context, Limits::default());
    let issue = missing.coverage_gap().unwrap();
    assert_eq!(issue.reason, CoverageReason::MissingInclude);
    assert_span(&issue.at, "app/main.cpp", caller, "<choice.hpp>");
    assert!(missing.parse().is_none());
}

#[test]
fn guards_undef_and_nested_arms_apply_only_to_the_active_context() {
    let main = r#"#include "guard.hpp"
#include "guard.hpp"
#undef FLAG
#if FLAG
#include "absent.hpp"
#elif !defined(FLAG)
#if 0
#include MACRO_HEADER
#else
int selected = VALUE;
#endif
#else
int extra;
#endif
"#;
    let header = "#ifndef GUARD\n#define GUARD\n#define VALUE 9\nint seen;\n#endif\n";
    let snapshot = memory(&[("main.cpp", main), ("guard.hpp", header)]);
    let unit = run(
        &snapshot,
        "main.cpp",
        &context(&[], &["FLAG"]),
        Limits::default(),
    );
    assert_complete(&unit);
    assert_eq!(unit.text().matches("int seen;").count(), 1);
    assert!(!unit.text().contains("extra"));
    let origin = unit.origin(span(unit.text(), "9")).unwrap();
    assert_span(&origin.spelling.unwrap(), "guard.hpp", header, "9");
    assert_span(
        &origin.expansion.unwrap().invocation,
        "main.cpp",
        main,
        "VALUE",
    );
    let guarded = unit.arms.iter().find(|arm| {
        arm.outcome == ArmOutcome::Skipped
            && matches!(
                &arm.consulted, Some((name, MacroOrigin::Source(_))) if name == "GUARD"
            )
    });
    assert!(guarded.is_some());
    assert!(unit.arms.iter().any(|arm| arm.outcome == ArmOutcome::Taken
        && arm.consulted == Some(("FLAG".into(), MacroOrigin::Undefined))));
}

#[test]
fn comments_literals_crlf_and_configured_values_have_precise_origins() {
    let main = concat!(
        "\u{feff}// λ #include \"no.hpp\"\r\n",
        "const char* raw = u8R\"tag(\r\n#include \"no.hpp\"\r\nDEFINE\\\r\n)tag\";\r\n",
        "/*\r\n#define DEFINE 7\r\n*/ int n = DEFINE;\r\n",
        "#\r\n",
        "#if 1\r\n",
        "const char* lit = \"DEFINE\";\r\n",
        "#endif",
    );
    let unit = run(
        &memory(&[("main.cpp", main)]),
        "main.cpp",
        &context(&[], &["DEFINE=42"]),
        Limits::default(),
    );
    assert_complete(&unit);
    assert!(unit.includes.is_empty());
    assert_eq!(unit.stats.expansions, 1);
    let origin = unit.origin(span(unit.text(), "42")).unwrap();
    assert!(origin.spelling.is_none());
    let expansion = origin.expansion.unwrap();
    assert!(expansion.replacement.is_none());
    let start = main.find("= DEFINE;").unwrap() + 2;
    assert_eq!(expansion.invocation.bytes, start..start + 6);
    let literal = unit
        .origin(span(unit.text(), "\"DEFINE\""))
        .unwrap()
        .spelling
        .unwrap();
    assert_span(&literal, "main.cpp", main, "\"DEFINE\"");
    let mid = span(unit.text(), "λ").start + 1;
    assert!(unit.origin(mid..mid + 1).is_none());
    assert!(unit.origin(0..unit.text().len() + 1).is_none());
    let reversed = Range { start: 3, end: 1 };
    assert!(unit.origin(reversed).is_none());
}

#[test]
fn limits_and_incomplete_expansions_withhold_the_semantic_tree() {
    let main = "#include \"api.hpp\"\nint n = LIMIT;\n";
    let api = "#define LIMIT 5\nint header;\n";
    let snapshot = memory(&[("main.cpp", main), ("api.hpp", api)]);
    let defaults = Limits::default();
    for (limits, expected) in [
        (
            Limits {
                file_bytes: 1,
                ..defaults
            },
            CoverageReason::FileByteLimit,
        ),
        (
            Limits {
                input_bytes: main.len() as u64,
                ..defaults
            },
            CoverageReason::InputByteLimit,
        ),
        (
            Limits {
                file_visits: 1,
                ..defaults
            },
            CoverageReason::FileVisitLimit,
        ),
        (
            Limits {
                include_depth: 0,
                ..defaults
            },
            CoverageReason::IncludeDepthLimit,
        ),
        (
            Limits {
                output_bytes: 1,
                ..defaults
            },
            CoverageReason::OutputByteLimit,
        ),
        (
            Limits {
                expansions: 0,
                ..defaults
            },
            CoverageReason::ExpansionLimit,
        ),
        (
            Limits {
                output_bytes: "int header;\nint n =  ".len(),
                ..defaults
            },
            CoverageReason::OutputByteLimit,
        ),
    ] {
        let unit = run(&snapshot, "main.cpp", &context(&[], &[]), limits);
        assert_eq!(unit.coverage_gap().unwrap().reason, expected);
        assert!(unit.parse().is_none());
        assert!(unit.stats.output_bytes <= limits.output_bytes);
        assert!(unit.stats.input_bytes <= limits.input_bytes);
    }
    let cycle = memory(&[("main.cpp", "#include \"main.cpp\"\n")]);
    let unit = run(&cycle, "main.cpp", &context(&[], &[]), defaults);
    assert_eq!(
        unit.coverage_gap().unwrap().reason,
        CoverageReason::IncludeDepthLimit
    );
    assert_eq!(unit.stats.file_visits, defaults.include_depth + 1);
}

#[test]
fn preprocessed_parse_recovery_preserves_original_sibling_spans() {
    let main = "#if FEATURE\nint bad() { return + ; }\n#endif\nvoid ok() {}";
    let unit = run(
        &memory(&[("main.cpp", main)]),
        "main.cpp",
        &context(&[], &["FEATURE"]),
        Limits::default(),
    );
    let tree = unit.parse().unwrap();
    let root = tree.root_node();
    assert!(root.has_error());
    let sibling = root.named_child(1).unwrap();
    assert!(!sibling.has_error());
    let spelling = unit.origin(sibling.byte_range()).unwrap().spelling.unwrap();
    assert_span(&spelling, "main.cpp", main, "void ok() {}");
}

#[test]
fn unsupported_input_cannot_establish_a_definite_context() {
    for (main, expected) in [
        ("#include HEADER\n", CoverageReason::UnsupportedInclude),
        (
            "#include \"../outside.hpp\"\n",
            CoverageReason::UnsupportedInclude,
        ),
        (
            "#if __cplusplus\nint n;\n#endif\n",
            CoverageReason::UnsupportedCondition,
        ),
        (
            "#if 1 + 2\nint n;\n#endif\n",
            CoverageReason::UnsupportedCondition,
        ),
        (
            "#if 0\n#else\n#else\n#endif\n",
            CoverageReason::InvalidConditional,
        ),
        ("#if 1\nint n;\n", CoverageReason::InvalidConditional),
        (
            "#if 0\n#en\\\ndif\n#else\nint n;\n#endif\n",
            CoverageReason::UnsupportedDirective,
        ),
        (
            "#define M(x) ns::f(x ## x)\nvoid h() { M(v); }\n",
            CoverageReason::UnsupportedMacro,
        ),
        (
            "#define F(x,x) ns::run(x)\n#if defined(F)\nint n;\n#endif\n",
            CoverageReason::UnsupportedMacro,
        ),
        (
            "#define F(x) ns::run(x)\n#define run 1\nvoid h() { F(arg); }\n",
            CoverageReason::UnsupportedMacro,
        ),
        (
            "#define F(x) ns::run(x)\n#define X 1\nvoid h() { F(X); }\n",
            CoverageReason::UnsupportedMacro,
        ),
        ("int n = __LINE__;\n", CoverageReason::UnsupportedSource),
    ] {
        let unit = run(
            &memory(&[("main.cpp", main)]),
            "main.cpp",
            &context(&[], &[]),
            Limits::default(),
        );
        assert_eq!(unit.coverage_gap().unwrap().reason, expected, "{main}");
        assert!(unit.parse().is_none());
    }
    let invalid = MemorySnapshot::new([("main.cpp".into(), vec![0xff])]).unwrap();
    let unit = run(&invalid, "main.cpp", &context(&[], &[]), Limits::default());
    assert_eq!(
        unit.coverage_gap().unwrap().reason,
        CoverageReason::InvalidUtf8
    );
}

#[test]
fn context_rejects_ambiguous_defines_and_outside_roots() {
    for defines in [
        vec!["X=1".into(), "X=0".into()],
        vec!["X=01".into()],
        vec!["X=-1".into()],
        vec!["=1".into()],
        vec!["__cplusplus=1".into()],
        vec!["F(x)=2".into()],
    ] {
        assert!(Context::new(&[], &defines).is_err());
    }
    assert!(Context::new(&["../outside".into()], &[]).is_err());
}

#[test]
fn boolean_literals_and_cxx23_elif_select_the_correct_arms() {
    let main = concat!(
        "#if true\nint from_true;\n#else\n#error wrong true arm\n#endif\n",
        "#if false\n#error wrong false arm\n#elif !false\nint from_not_false;\n#endif\n",
        "#if 0\n#error first arm\n",
        "#elifdef FEATURE\nint with_feature;\n",
        "#elifndef FEATURE\nint without_feature;\n",
        "#else\n#error wrong fallback\n#endif\n",
    );
    let snapshot = memory(&[("main.cpp", main)]);
    for (defines, selected, skipped) in [
        (
            &["FEATURE=0"][..],
            "int with_feature;",
            "int without_feature;",
        ),
        (&[][..], "int without_feature;", "int with_feature;"),
    ] {
        let unit = run(
            &snapshot,
            "main.cpp",
            &context(&[], defines),
            Limits::default(),
        );
        assert_complete(&unit);
        assert!(unit.text().contains("int from_true;"));
        assert!(unit.text().contains("int from_not_false;"));
        assert!(unit.text().contains(selected));
        assert!(!unit.text().contains(skipped));
        assert_eq!(
            unit.arms
                .iter()
                .filter(|arm| arm.outcome == ArmOutcome::Taken)
                .count(),
            3
        );
    }
}

#[test]
fn platform_conditionals_require_target_information() {
    for directive in [
        "#ifdef _WIN32",
        "#if defined(_MSC_VER)",
        "#if _MSVC_LANG",
        "#if _WIN64",
    ] {
        let main = format!("{directive}\nint selected;\n#else\nint fallback;\n#endif\n");
        let unit = run(
            &memory(&[("main.cpp", &main)]),
            "main.cpp",
            &context(&[], &[]),
            Limits::default(),
        );
        assert_eq!(
            unit.coverage_gap().unwrap().reason,
            CoverageReason::UnsupportedCondition
        );
        assert_span(
            &unit.coverage_gap().unwrap().at,
            "main.cpp",
            &main,
            directive,
        );
        assert!(unit.parse().is_none());
    }

    let main = concat!(
        "#ifdef _WIN32\nint target = _MSC_VER;\n#endif\n",
        "#undef _WIN32\n#ifndef _WIN32\nint explicitly_undefined;\n#endif\n"
    );
    let unit = run(
        &memory(&[("main.cpp", main)]),
        "main.cpp",
        &context(&[], &["_WIN32=0", "_MSC_VER=1940"]),
        Limits::default(),
    );
    assert_complete(&unit);
    assert!(unit.text().contains("1940"));
    assert!(unit.text().contains("explicitly_undefined"));

    let main = "#if true\nint available;\n#elifdef _WIN32\n#error unreachable\n#endif\n";
    let unit = run(
        &memory(&[("main.cpp", main)]),
        "main.cpp",
        &context(&[], &[]),
        Limits::default(),
    );
    assert_complete(&unit);
    assert!(unit.arms[1].consulted.is_none());
}

#[test]
fn erased_include_components_cannot_select_an_earlier_header() {
    let main = "#include <sub/../api.hpp>\n";
    let files = [
        ("main.cpp", main),
        ("late/api.hpp", "int right;\n"),
        ("late/sub/witness.hpp", ""),
        ("early/api.hpp", "int wrong;\n"),
    ];
    let context = context(&["early", "late"], &[]);
    let unit = run(&memory(&files), "main.cpp", &context, Limits::default());
    let issue = unit.coverage_gap().unwrap();
    assert_eq!(issue.reason, CoverageReason::UnsupportedInclude);
    assert_span(&issue.at, "main.cpp", main, "<sub/../api.hpp>");
    assert!(unit.includes.is_empty());
    assert!(unit.parse().is_none());

    let unit = run(
        &memory(&files[..3]),
        "main.cpp",
        &context,
        Limits::default(),
    );
    assert_complete(&unit);
    assert_eq!(unit.includes[0].target, Path::new("late/api.hpp"));
    assert_eq!(unit.text(), "int right;\n");
}

#[test]
fn bare_cr_reports_the_original_line_break_instead_of_hiding_code() {
    for main in ["// comment\rint live;\r", "// comment\r\nint live;\r"] {
        let unit = run(
            &memory(&[("main.cpp", main)]),
            "main.cpp",
            &context(&[], &[]),
            Limits::default(),
        );
        let issue = unit.coverage_gap().unwrap();
        assert_eq!(issue.reason, CoverageReason::UnsupportedSource);
        let offset = main
            .bytes()
            .enumerate()
            .find(|(i, b)| *b == b'\r' && main.as_bytes().get(i + 1) != Some(&b'\n'))
            .unwrap()
            .0;
        assert_eq!(issue.at.bytes, offset..offset + 1);
        assert_eq!(&*issue.at.path, Path::new("main.cpp"));
        assert!(unit.parse().is_none());
    }
}

#[test]
fn function_macro_names_are_expanded_only_at_calls() {
    let main = concat!(
        "#define F(x) ns::run(x)\n",
        "#define G(x) ((x) + 1)\n",
        "#if F\n#error bare function macro evaluates as zero\n#endif\n",
        "int F = 1, G = F;\n",
        "void use(int x) { F /* gap */ (x); }\n",
    );
    let unit = run(
        &memory(&[("main.cpp", main)]),
        "main.cpp",
        &context(&[], &[]),
        Limits::default(),
    );
    assert_complete(&unit);
    assert_eq!(unit.stats.expansions, 1);
    let declaration = unit.origin(span(unit.text(), "int F = 1, G = F;")).unwrap();
    assert_span(
        &declaration.spelling.unwrap(),
        "main.cpp",
        main,
        "int F = 1, G = F;",
    );
    assert!(declaration.expansion.is_none());
    let expansion = unit
        .origin(span(unit.text(), "ns::run(x)"))
        .unwrap()
        .expansion
        .unwrap();
    assert_span(&expansion.invocation, "main.cpp", main, "F /* gap */ (x)");

    let main = "#define F(x) ns::run(x)\nvoid use(int x) { F\n(x); }\n";
    let unit = run(
        &memory(&[("main.cpp", main)]),
        "main.cpp",
        &context(&[], &[]),
        Limits::default(),
    );
    assert_eq!(
        unit.coverage_gap().unwrap().reason,
        CoverageReason::UnsupportedMacro
    );
}

#[test]
fn synthetic_newline_cannot_splice_an_eof_comment_into_the_includer() {
    let main = "#include \"api.hpp\"\nint live;\n";
    for header in [
        "int from_header; // ends with a slash \\",
        "int from_header; // ends with whitespace \\ \t",
    ] {
        let snapshot = memory(&[("main.cpp", main), ("api.hpp", header)]);
        let unit = run(&snapshot, "main.cpp", &context(&[], &[]), Limits::default());
        assert_complete(&unit);
        let tree = unit.parse().unwrap();
        let root = tree.root_node();
        let live = root.named_child(root.named_child_count() - 1).unwrap();
        assert_eq!(&unit.text()[live.byte_range()], "int live;");
        let original = unit.origin(live.byte_range()).unwrap().spelling.unwrap();
        assert_span(&original, "main.cpp", main, "int live;");
    }
}

#[test]
fn identical_decimal_redefinitions_preserve_source_origins() {
    let main = "#include \"api.hpp\"\nint n = FEATURE;\n";
    let header = "#define FEATURE 1\n";
    let snapshot = memory(&[("main.cpp", main), ("api.hpp", header)]);
    let unit = run(
        &snapshot,
        "main.cpp",
        &context(&[], &["FEATURE=1"]),
        Limits::default(),
    );
    assert_complete(&unit);
    let origin = unit.origin(span(unit.text(), "1")).unwrap();
    assert_span(&origin.spelling.unwrap(), "api.hpp", header, "1");
    assert_span(
        &origin.expansion.unwrap().invocation,
        "main.cpp",
        main,
        "FEATURE",
    );

    let unit = run(
        &snapshot,
        "main.cpp",
        &context(&[], &["FEATURE=2"]),
        Limits::default(),
    );
    assert_eq!(
        unit.coverage_gap().unwrap().reason,
        CoverageReason::UnsupportedMacro
    );

    let repeated = "#define FEATURE 1\n#define FEATURE 1 /* same token */\nint n = FEATURE;\n";
    let unit = run(
        &memory(&[("main.cpp", repeated)]),
        "main.cpp",
        &context(&[], &[]),
        Limits::default(),
    );
    assert_complete(&unit);
    assert_eq!(unit.stats.expansions, 1);
}

#[test]
fn literal_header_names_keep_internal_spaces_and_search_order() {
    let main =
        "#include /* before */ \"sub dir/api.hpp\"\n#include <sub dir/api.hpp> /* after */\n";
    let snapshot = memory(&[
        ("app/main.cpp", main),
        ("app/sub dir/api.hpp", "int local;\n"),
        ("early/sub dir/api.hpp", "int ordered;\n"),
        ("late/sub dir/api.hpp", "int wrong;\n"),
    ]);
    let unit = run(
        &snapshot,
        "app/main.cpp",
        &context(&["early", "late"], &[]),
        Limits::default(),
    );
    assert_complete(&unit);
    assert_eq!(unit.text(), "int local;\nint ordered;\n");
    assert_eq!(unit.includes[0].target, Path::new("app/sub dir/api.hpp"));
    assert_eq!(unit.includes[1].target, Path::new("early/sub dir/api.hpp"));
    assert_span(
        &unit.includes[0].literal,
        "app/main.cpp",
        main,
        "\"sub dir/api.hpp\"",
    );
    assert_span(
        &unit.includes[1].literal,
        "app/main.cpp",
        main,
        "<sub dir/api.hpp>",
    );
}
