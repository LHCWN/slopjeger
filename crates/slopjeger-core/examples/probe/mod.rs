//! Each case specifies the exact original bytes of a named node.
//! The surrounding text deliberately includes non-ASCII and CRLF input.
use Expected::*;

enum Expected {
    Clean,
    RecoveredSibling,
    MemberPointer,
}

struct Case {
    name: &'static str,
    source: &'static str,
    kind: &'static str,
    span: std::ops::Range<usize>,
    expected: Expected,
}

macro_rules! case {
    ($name:literal, $kind:literal, $before:literal, $span:literal, $after:literal, $expected:ident) => {
        Case {
            name: $name,
            source: concat!($before, $span, $after),
            kind: $kind,
            span: $before.len()..concat!($before, $span).len(),
            expected: $expected,
        }
    };
}

const CASES: &[Case] = &[
    case!(
        "template",
        "template_declaration",
        "// π\r\n",
        "template<class T> T id(T v) { return v; }",
        "\r\n",
        Clean
    ),
    case!(
        "alias",
        "alias_declaration",
        "namespace api { ",
        "using Size = unsigned long;",
        " }",
        Clean
    ),
    case!(
        "catch",
        "catch_clause",
        "void f() { try { g(); } ",
        "catch (const Error& e) { log(e); }",
        " }",
        Clean
    ),
    case!(
        "assertion",
        "call_expression",
        "void check() { ",
        "EXPECT_EQ(a, b)",
        "; }",
        Clean
    ),
    case!(
        "conditional",
        "declaration",
        "#if FEATURE\n",
        "int active;",
        "\n#else\nint fallback;\n#endif\n",
        Clean
    ),
    case!(
        "header",
        "field_declaration",
        "#ifndef API_H\n#define API_H\nstruct Api { ",
        "int read() const;",
        " };\n#endif\n",
        Clean
    ),
    case!(
        "recovery",
        "function_definition",
        "int broken() { return + ; }\n",
        "void healthy() {}",
        "\n",
        RecoveredSibling
    ),
    case!(
        "after-recovery",
        "return_statement",
        "int clean() { ",
        "return 42;",
        " }",
        Clean
    ),
    case!(
        "member-pointer",
        "return_statement",
        "int read(S* obj, int S::*field) { ",
        "return obj->*field;",
        " }",
        MemberPointer
    ),
];

pub fn run(reference: bool) {
    for case in CASES {
        let parsed = super::parse(case.source);
        let root = parsed.tree.root_node();
        let (root_error, abstain, rewritten) = match (&case.expected, reference) {
            (Clean, _) => (false, false, false),
            (RecoveredSibling, _) => (true, false, false),
            (MemberPointer, false) => (true, true, false),
            (MemberPointer, true) => (false, false, true),
        };
        let node = root
            .named_descendant_for_byte_range(case.span.start, case.span.end)
            .expect(case.name);
        println!(
            "{} {} {}..{} errors={} rewritten={} abstain={}",
            case.name,
            node.kind(),
            node.start_byte(),
            node.end_byte(),
            root.has_error(),
            parsed.source.as_bytes() != case.source.as_bytes(),
            node.has_error()
        );
        assert_eq!(root.has_error(), root_error, "{}", case.name);
        assert_eq!(node.kind(), case.kind, "{}", case.name);
        assert_eq!(node.byte_range(), case.span, "{}", case.name);
        assert_eq!(node.has_error(), abstain, "{}", case.name);
        assert_eq!(parsed.source.len(), case.source.len(), "{}", case.name);
        assert_eq!(
            parsed.source.as_bytes() != case.source.as_bytes(),
            rewritten,
            "{}",
            case.name
        );
    }
}
