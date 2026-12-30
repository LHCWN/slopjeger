use slopjeger_core::config::{Overrides, Settings};
use slopjeger_core::diagnostic::Report;
use slopjeger_core::engine::{scan, ScanOptions};
use slopjeger_core::source::MemorySnapshot;

const API: &str = include_str!("fixtures/local/api.hpp");
const POLICY: &str = include_str!("fixtures/local/policy.toml");
const LOSSY: &str = "errors.lossy-conversion";
const FAILURE: &str = "errors.failure-as-success";
const MIXED: &str = "errors.mixed-domain-channels";
const IGNORED: &str = "errors.ignored-result";
const STUB: &str = "errors.placeholder-success";

fn run(id: &str, source: &str, header: &str, entry: &str) -> (String, Report) {
    run_with_policy(id, source, header, entry, POLICY, false)
}

fn run_with_policy(
    id: &str,
    source: &str,
    header: &str,
    entry: &str,
    policy: &str,
    strict_coverage: bool,
) -> (String, Report) {
    let source = format!("#include \"api.hpp\"\n{source}\n");
    let snapshot = MemorySnapshot::new([
        (entry.into(), source.as_bytes().to_vec()),
        ("api.hpp".into(), header.as_bytes().to_vec()),
    ])
    .unwrap();
    let settings = Settings::new(
        policy,
        "",
        Overrides {
            only: vec![id.into()],
            strict_coverage,
            ..Overrides::default()
        },
    )
    .unwrap();
    (source, scan(&snapshot, &settings, ScanOptions::default()))
}

struct Positive<'a> {
    source: &'a str,
    primary: &'a str,
    role: &'a str,
    witness: &'a str,
}

fn positive<'a>(
    source: &'a str,
    primary: &'a str,
    role: &'a str,
    witness: &'a str,
) -> Positive<'a> {
    Positive {
        source,
        primary,
        role,
        witness,
    }
}

fn cases(id: &str, positives: &[Positive<'_>], negatives: &[&str], unknown: &[(&str, &str)]) {
    assert!(positives.len() >= 5 && negatives.len() >= 5 && unknown.len() >= 3);
    for case in positives {
        let (source, report) = run(id, case.source, API, "main.cpp");
        assert_eq!(report.summary.exit_code, 0, "{source}");
        assert!(report.coverage.complete, "{source}\n{report:?}");
        let [finding] = report.findings.as_slice() else {
            panic!("expected one {id} finding in {source}\n{report:?}");
        };
        assert_eq!(finding.rule_id, id, "{source}");
        assert_eq!(finding.rule_version, 1);
        assert_eq!(finding.path, "main.cpp");
        assert_eq!(finding.confidence, "high");
        assert!(!finding.blocking);
        assert!(!finding.evidence.is_empty());
        assert_eq!(
            &source[finding.range.start_byte..finding.range.end_byte],
            case.primary
        );
        let site = finding
            .related_locations
            .iter()
            .find(|site| site.role == Some(case.role))
            .unwrap();
        let original = match site.path.as_str() {
            "main.cpp" => &source,
            "api.hpp" => API,
            other => panic!("unexpected witness path {other}"),
        };
        assert_eq!(
            &original[site.range.start_byte..site.range.end_byte],
            case.witness
        );
    }
    for source in negatives {
        let (_, report) = run(id, source, API, "main.cpp");
        assert!(
            report.findings.is_empty() && report.coverage.complete,
            "{source}\n{report:?}"
        );
    }
    for (source, reason) in unknown {
        let (_, report) = run(id, source, API, "main.cpp");
        assert!(
            report.findings.is_empty() && !report.coverage.complete,
            "{source}\n{report:?}"
        );
        assert!(
            report
                .coverage
                .issues
                .iter()
                .any(|issue| issue.reason == *reason),
            "{source}\n{report:?}"
        );
    }
}

#[test]
fn lossy_conversion_cases() {
    cases(LOSSY, &[
        positive("std::optional<Value> run(Path const& p){ auto r=io::open(p); if(!r) return std::nullopt; return {}; }", "return std::nullopt;", "failure_guard", "(!r)"),
        positive("std::optional<Value> run(Path const& p){ auto r=OPEN(p); if(!r) return {}; return {}; }", "return {};", "macro_invocation", "OPEN(p)"),
        positive("std::optional<Value> run(Path const& p){ const auto r=(io::open(p)); if(!r.has_value()){return {};} return {}; }", "return {};", "binding", "r"),
        positive("int run(Path const& p){ auto r=io::open(p); if(!r) return -/**/1; return 0; }", "return -/**/1;", "call", "io::open(p)"),
        positive("bool run(Path const& p,bool b,bool c){ auto r=io::open(p); if(!r) return false; return true; }", "return false;", "selected_declaration", "std::expected<Value, Error> open(Path const&, int = 0);"),
    ], &[
        "std::optional<Value> run(Path const& p){ auto r=io::find(p); if(!r) return std::nullopt; return {}; }",
        "std::optional<Value> run(Path const& p){ auto r=io::open(p); if(r) return {}; return {}; }",
        "int run(Path const& p){ auto r=io::open(p); if(!r) return 0; return 0; }",
        "std::expected<Value,Error> run(Path const& p){ auto r=io::open(p); if(!r) return std::unexpected(Error{}); return r; }",
        "std::optional<Value> run(Path const& p){ auto r=io::open(p); if(!r) {auto g=[]()->std::optional<Value>{return {};};} return {}; }",
    ], &[
        ("std::optional<Value> run(Path const& p){ auto r=io::missing(p); if(!r) return {}; return {}; }","no_call_candidate"),
        ("std::optional<Value> run(Path const& p){ auto r=io::open(p); mutate(r); if(!r) return {}; return {}; }","unsupported_local_flow"),
        ("using Result=std::optional<Value>; Result run(Path const& p){ auto r=io::open(p); if(!r) return {}; return {}; }","unresolved_return_contract"),
    ]);
}

#[test]
fn failure_as_success_cases() {
    cases(FAILURE, &[
        positive("std::expected<void,Error> run(Path const& p){ auto r=io::open(p); if(!r) return {}; return {}; }","return {};","failure_guard","(!r)"),
        positive("int run(Path const& p){ auto r=OPEN(p); if(!r.has_value()){return 0;} return 0; }","return 0;","macro_replacement","io::open(x)"),
        positive("int run(Path const& p){ auto status=io::status(p); if(0 != status) return 0; return 0; }","return 0;","binding","status"),
        positive("bool run(Path const& p,bool b,bool c){ auto ready=io::ready(p); if(!ready) return true; return true; }","return true;","call","io::ready(p)"),
        positive("std::expected<void,Error> run(Path const& p){ try {io::recover();} catch(const DomainError& e){ return {}; } return {}; }","return {};","catch_handler","(const DomainError& e)"),
        positive("int run(Path const& p){ try {io::recover();} catch(...){ ::io::log(); return 0; } return 0; }","return 0;","logging_call","::io::log()"),
        positive("int run(Path const& p){ try {io::recover(); return -1;} catch(...){return 0;} }","return 0;","catch_handler","(...)"),
        positive("int run(Path const& p){ try {throw 1;} catch(const DomainError&){return -1;} catch(const int&){return 0;} }","return 0;","catch_handler","(const int&)"),
        positive("int run(Path const& p){ try {throw true;} catch(int){return -1;} catch(...){return 0;} }","return 0;","catch_handler","(...)"),
        positive("int run(Path const& p){ try {throw ::DomainError{};} catch(const NetworkError&){return -1;} catch(const DomainError&){return 0;} }","return 0;","catch_handler","(const DomainError&)"),
        positive("struct Fallible { Fallible(); }; std::expected<Fallible,Error> run(){ try{return {};}catch(...){return {};} }","return {};","catch_handler","(...)"),
    ], &[
        "int run(Path const& p){ try {io::recover();} catch(...){ ::io::recover(); return 0; } return 0; }",
        "int run(Path const& p){ auto r=io::open(p); if(!r){::io::recover(); return 0;} return 0; }",
        "int run(Path const& p){ auto r=io::find(p); if(!r) return 0; return 0; }",
        "int run(Path const& p){ auto r=io::status(p); if(r==0) return 0; return 0; }",
        "int run(Path const& p){ auto r=io::open(p); if(!r) return -1; return 0; }",
        "int run(Path const& p){ auto nested=[] {try{io::recover();}catch(...){return 0;} return 0;}; return nested(); }",
        "int run(Path const& p){ try{ return 0; } catch(...){return 0;} }",
        "int run(Path const& p){ try{ 0; { return -1; } } catch(...){::io::log(); return 0;} }",
        "std::expected<void,Error> run(){ try{ 0; } catch(...){return {};} return {}; }",
        "int run(Path const& p){ try{ throw 1; } catch(const DomainError&){return 0;} catch(...){return -1;} }",
        "int run(Path const& p){ try{ throw 1; } catch(int){return -1;} catch(...){return 0;} }",
        "int run(Path const& p){ try{ throw DomainError{}; } catch(const DomainError&){return -1;} catch(...){return 0;} }",
        "int run(Path const& p){ try{ return -1; io::recover(); } catch(...){return 0;} }",
        "int run(Path const& p){ try{ 0; {return -1; io::recover();} io::log(); } catch(...){return 0;} }",
        "int run(Path const& p){ try{ if(true) return -1; io::recover(); } catch(...){return 0;} }",
        "int run(Path const& p){ try{ 1; throw DomainError{}; } catch(const DomainError&){return -1;} catch(...){return 0;} }",
    ], &[
        ("int unmodeled(Path const& p){ auto r=io::open(p); if(!r) return 0; return 0; }","unresolved_return_contract"),
        ("int run(Path const& p){ auto r=io::missing(p); if(!r) return 0; return 0; }","no_call_candidate"),
        ("int run(Path const& p){ auto r=io::open(p); mutate(r); if(!r) return 0; return 0; }","unsupported_local_flow"),
        ("using Code=int; int run(Path const& p){try{throw 1;}catch(Code){return 0;}catch(...){return -1;}}","unsupported_local_flow"),
        ("struct Fallible { Fallible(); }; int run(Path const& p){try{throw Fallible{};}catch(const Fallible&){return 0;}catch(...){return -1;}}","unsupported_local_flow"),
    ]);
}

#[test]
fn mixed_domain_channel_cases() {
    cases(MIXED, &[
        positive("int run(Path const& p,bool b){ if(b) throw DomainError{}; return -1; }","throw DomainError{};","error_return","return -1;"),
        positive("bool run(Path const& p,bool b,bool c){ if(b){throw ::DomainError{};} return false; }","throw ::DomainError{};","error_return","return false;"),
        positive("std::expected<Value,Error> run(Path const& p,bool b){ if(b){throw DomainError{};} return std::unexpected(Error{}); }","throw DomainError{};","error_return","return std::unexpected(Error{});"),
        positive("std::expected<Value,Error> run(Path const& p,bool b){ if(b) return ::std::unexpected{Error{}}; else throw DomainError{}; }","throw DomainError{};","error_return","return ::std::unexpected{Error{}};"),
        positive("int run(Path const& p,bool b){ if(b) return -1; throw DomainError{}; }","throw DomainError{};","error_return","return -1;"),
        positive("int run(Path const& p,bool b){ try{io::recover();}catch(...){io::log();} if(b) throw DomainError{}; return -1; }","throw DomainError{};","error_return","return -1;"),
        positive("int run(Path const& p,bool b){ while(false){} for(;false;){} do{}while(false); if(b) throw DomainError{}; return -1; }","throw DomainError{};","error_return","return -1;"),
    ], &[
        "int run(Path const& p,bool b){ try{throw DomainError{};}catch(const DomainError& e){return -1;} return -1; }",
        "int run(Path const& p,bool b){ if(b) throw NetworkError{}; return -1; }",
        "int run(Path const& p,bool b){ if(b) throw DomainError{}; return 0; }",
        "int run(Path const& p,bool b){ auto lambda=[] {throw DomainError{};}; return -1; }",
        "std::expected<Value,Error> allowed(Path const& p,bool b){ if(b) throw DomainError{}; return std::unexpected(Error{}); }",
        "int run(Path const& p,bool b){ if(false) throw DomainError{}; return -1; }",
        "int run(Path const& p,bool b){ if(0) throw DomainError{}; return -1; }",
        "int run(Path const& p,bool b){ if(true) throw DomainError{}; return -1; }",
        "int run(Path const& p,bool b){ if(b) return -1; if(true){io::recover(); return 0;} throw DomainError{}; }",
        "int run(Path const& p,bool b){ if(b) return -1; if(b){io::recover(); return 0;} else {io::log(); return 0;} throw DomainError{}; }",
        "int run(Path const& p,bool b){ try{return 0;}catch(...){return 0;} if(b) return -1; throw DomainError{}; }",
        "int run(Path const& p,bool b){ try{return 0;}catch(...){io::recover();} if(b) return -1; throw DomainError{}; }",
        "int run(Path const& p,bool b){ volatile int progress=0; for(;;){progress=1;} if(b) throw DomainError{}; return -1; }",
        "int run(Path const& p,bool b){ volatile int progress=0; while(true){progress=1;} if(b) throw DomainError{}; return -1; }",
    ], &[
        ("int run(Path const& p,bool b){ if(b) return -1; throw DomainError{broken(}; }","parse_error"),
        ("int run(Path const& p,bool b){ if(b) throw Missing{}; return -1; }","unresolved_domain_exception"),
        ("int run(Path const& p,bool b){ struct DomainError{}; if(b) throw DomainError{}; return -1; }","unresolved_domain_exception"),
        ("std::expected<Value,Error> run(Path const& p,bool b){ struct std{}; if(b) throw DomainError{}; return std::unexpected(Error{}); }","unresolved_return_contract"),
        ("int unmodeled(Path const& p,bool b){ if(b) throw DomainError{}; return -1; }","unresolved_return_contract"),
    ]);
}

#[test]
fn ignored_result_cases() {
    cases(
        IGNORED,
        &[
            positive(
                "[[nodiscard]] int read_number(); void run(){ read_number(); }",
                "read_number()",
                "nodiscard_attribute",
                "[[nodiscard]]",
            ),
            positive(
                "void run(Path const& p){ io::open(p); }",
                "io::open(p)",
                "selected_declaration",
                "std::expected<Value, Error> open(Path const&, int = 0);",
            ),
            positive(
                "void run(Path const& p){ OPEN(p); }",
                "OPEN(p)",
                "macro_replacement",
                "io::open(x)",
            ),
            positive(
                "void run(Path const& p){ io::status(p); }",
                "io::status(p)",
                "selected_declaration",
                "int status(Path const&);",
            ),
            positive(
                "void run(Path const& p){ io::number(p); }",
                "io::number(p)",
                "nodiscard_attribute",
                "[[nodiscard]]",
            ),
            positive(
                "void run(Path const& p){ io::annotated(p); }",
                "io::annotated(p)",
                "nodiscard_attribute",
                "[[nodiscard(\"read this\")]]",
            ),
            positive(
                "void run(Path const& p){ auto r=io::status(p); r = 0; }",
                "r = 0;",
                "binding",
                "r",
            ),
            positive(
                "[[nodiscard]] [[maybe_unused]] int read_number(); void run(){ read_number(); }",
                "read_number()",
                "nodiscard_attribute",
                "[[nodiscard]]",
            ),
            positive(
                "[[maybe_unused]] int read_number(); [[nodiscard]] int read_number(); void run(){ read_number(); }",
                "read_number()",
                "nodiscard_attribute",
                "[[nodiscard]]",
            ),
            positive(
                "[[nodiscard]] int read_number(); [[maybe_unused]] int read_number(); void run(){ read_number(); }",
                "read_number()",
                "nodiscard_attribute",
                "[[nodiscard]]",
            ),
            positive(
                "[[nodiscard, maybe_unused]] int read_number(); void run(){ read_number(); }",
                "read_number()",
                "nodiscard_attribute",
                "[[nodiscard, maybe_unused]]",
            ),
            positive(
                "[[nodiscard]] const int read_number(); void run(){ auto r = ::read_number(); r = 0; }",
                "r = 0;",
                "nodiscard_attribute",
                "[[nodiscard]]",
            ),
        ],
        &[
            "void run(Path const& p){ (void)io::open(p); }",
            "void run(Path const& p){ static_cast<void>(io::open(p)); }",
            "void run(Path const& p){ io::plain(p); }",
            "void run(Path const& p){ io::find(p); }",
            "void run(const char* p){ io::open(p); }",
            "void run(Path const& p){ auto r=io::open(p); consume(r); }",
            "void run(Path const& p){ auto r=io::status(p); r = use(r); }",
            "void run(Path const& p){ auto r=io::open(p); r = io::open(p); }",
            "struct Payload { void audit(); Payload& operator=(Payload const& rhs){ audit(); return *this; } }; std::expected<Payload, Error> read(); void run(){ auto r = ::read(); r = ::read(); }",
        ],
        &[
            (
                "void run(Path const& p){ io::missing(p); }",
                "no_call_candidate",
            ),
            (
                "void run(Path const& p){ io::open(make_path()); }",
                "unsupported_call_lookup",
            ),
            ("void run(Path const& p){ io::open(p; }", "parse_error"),
        ],
    );
}

#[test]
fn placeholder_success_cases() {
    cases(STUB, &[
        positive("bool run(Path const& p){\n// TODO: implement\nreturn true;\n}","return true;","stub_marker","// TODO: implement"),
        positive("int run(Path const& p){\n// stub\nreturn 0;\n}","return 0;","stub_marker","// stub"),
        positive("std::expected<void,Error> run(Path const& p){\n/* Not implemented */\nreturn {};\n}","return {};","stub_marker","/* Not implemented */"),
        positive("bool run(Path const& p,bool b,bool c){\n// FIXME implement this\nreturn true;\n}","return true;","stub_marker","// FIXME implement this"),
        positive("bool run(Path const& p){\r\n// TODO\r\nreturn (true);\r\n}","return (true);","stub_marker","// TODO"),
    ], &[
        "bool run(Path const& p){return true;}",
        "bool run(Path const& p){\n// TODO: optimize\nreturn true;\n}",
        "bool run(Path const& p){\n// mock: deliberate\n// TODO: implement\nreturn true;\n}",
        "bool run(Path const& p){\n// TODO: implement\nreturn true;\n// mock: deliberate\n}",
        "bool run(Path const& p){\n// TODO: implement\nreturn /* mock: deliberate */ true;\n}",
        "bool run(Path const& p){\nreturn /* TODO: implement */ true;\n}",
        "bool run(Path const& p){\nreturn true;\n// TODO: implement\n}",
        "bool run(Path const& p){\n// not implemented\nreturn false;\n}",
        "int run(Path const& p){\n// stub\nreturn -1;\n}",
        "bool run(Path const& p){\n// stub\nrecover(); return true;\n}",
        "struct Mock { bool run(){\n// stub\nreturn true;\n} };",
    ], &[
        ("int unmodeled(Path const& p){\n// stub\nreturn 0;\n}","unresolved_return_contract"),
        ("using Flag=bool; Flag run(Path const& p){\n// stub\nreturn true;\n}","unresolved_return_contract"),
        ("#define SUCCESS 0\nint run(Path const& p){\n// stub\nreturn SUCCESS;\n}","unmapped_semantic_origin"),
    ]);
    let (_, report) = run(
        STUB,
        "bool run(Path const& p){\n// stub\nreturn true;\n}",
        API,
        "mock.cpp",
    );
    assert!(report.findings.is_empty() && report.coverage.complete);
}

#[test]
fn selected_rules_share_uncertainty_for_one_unresolved_failure_path() {
    let snapshot = MemorySnapshot::new([
        ("api.hpp".into(), API.as_bytes().to_vec()),
        ("main.cpp".into(), b"#include \"api.hpp\"\nint run(Path const& p){ auto r=io::missing(p); if(!r) return 0; return 0; }".to_vec()),
    ]).unwrap();
    let settings = Settings::new(
        POLICY,
        "",
        Overrides {
            only: vec![LOSSY.into(), FAILURE.into()],
            ..Overrides::default()
        },
    )
    .unwrap();
    let report = scan(&snapshot, &settings, ScanOptions::default());
    assert!(report.findings.is_empty());
    let [issue] = report.coverage.issues.as_slice() else {
        panic!("expected one coverage issue: {report:?}");
    };
    assert_eq!(issue.reason, "no_call_candidate");
    assert_eq!(issue.location.as_ref().unwrap().path, "main.cpp");
}

#[test]
fn configured_logging_distinguishes_default_arguments_and_unresolved_calls() {
    let source = "int run(Path const& p){ try{io::recover();} catch(...){::io::log(); return 0;} return 0; }";
    let defaulted = API.replace(
        "void log();",
        "bool recover_status();\nvoid log(bool recovered = recover_status());",
    );
    let policy = POLICY.replace(
        "name = \"io::log\"\nparameter_types = []",
        "name = \"io::log\"\nparameter_types = [\"bool\"]",
    );

    let (_, recovery) = run_with_policy(FAILURE, source, &defaulted, "main.cpp", &policy, true);
    assert!(recovery.findings.is_empty() && recovery.coverage.complete);
    assert_eq!(recovery.summary.exit_code, 0);

    for (logger, reason) in [
        ("void log() noexcept;", "unsupported_call_lookup"),
        (
            "void log();\nvoid log(bool recovered = true);",
            "unresolved_overload",
        ),
    ] {
        let header = API.replace("void log();", logger);
        let (source, unresolved) =
            run_with_policy(FAILURE, source, &header, "main.cpp", POLICY, true);
        assert!(unresolved.findings.is_empty() && !unresolved.coverage.complete);
        assert_eq!(unresolved.summary.exit_code, 2);
        let [issue] = unresolved.coverage.issues.as_slice() else {
            panic!("expected one coverage issue: {unresolved:?}");
        };
        assert_eq!(issue.reason, reason);
        let location = issue.location.as_ref().unwrap();
        assert_eq!(location.path, "main.cpp");
        assert_eq!(
            &source[location.range.start_byte..location.range.end_byte],
            "return 0;"
        );
    }

    let header = API.replace("void log();", "void log() noexcept;");
    let source = source.replace("io::recover();", "return 0;");
    let (_, unreachable) = run_with_policy(FAILURE, &source, &header, "main.cpp", POLICY, true);
    assert!(unreachable.findings.is_empty() && unreachable.coverage.complete);
    assert_eq!(unreachable.summary.exit_code, 0);
}

#[test]
fn unexpected_resolves_with_redeclarations_and_deduction_guides() {
    let source = "std::expected<Value,Error> run(Path const& p,bool b){ if(b) throw DomainError{}; return std::unexpected(Error{}); }";
    let class_template = "template<class E> struct unexpected {\n    explicit unexpected(E);\n};";
    for (before, after) in [
        ("template<typename T> class unexpected;\n", ""),
        ("", "\ntemplate<class E> unexpected(E) -> unexpected<E>;"),
        (
            "template<class E> struct unexpected;\n",
            "\ntemplate<typename E> unexpected(E) -> ::std::unexpected<E>;",
        ),
    ] {
        let header = API.replace(class_template, &format!("{before}{class_template}{after}"));
        let (source, report) = run_with_policy(MIXED, source, &header, "main.cpp", POLICY, true);
        assert!(report.coverage.complete, "{report:?}");
        let [finding] = report.findings.as_slice() else {
            panic!("expected one finding: {report:?}")
        };
        assert_eq!(finding.rule_id, MIXED);
        assert_eq!(
            &source[finding.range.start_byte..finding.range.end_byte],
            "throw DomainError{};"
        );
        let [site] = finding.related_locations.as_slice() else {
            panic!("expected error return evidence: {finding:?}")
        };
        assert_eq!(site.role, Some("error_return"));
        assert_eq!(site.path, "main.cpp");
        assert_eq!(
            &source[site.range.start_byte..site.range.end_byte],
            "return std::unexpected(Error{});"
        );
    }

    let header = API.replace(
        class_template,
        &format!("{class_template}\ntemplate<class E> auto unexpected(E) -> unexpected<E>;"),
    );
    let (_, competing) = run_with_policy(MIXED, source, &header, "main.cpp", POLICY, true);
    assert!(competing.findings.is_empty() && !competing.coverage.complete);
    assert_eq!(
        competing.coverage.issues[0].reason,
        "unresolved_return_contract"
    );
}

#[test]
fn damaged_try_leaves_an_unaffected_function_analyzable() {
    let source = r#"
int run(Path const& p) {
    try { broken( ; } catch (...) { return 0; }
    return -1;
}
std::expected<void,Error> healthy(Path const& p) {
    try { io::recover(); } catch (const DomainError& error) { return {}; }
    return {};
}
"#;
    let (source, report) = run(FAILURE, source, API, "main.cpp");
    assert_eq!(report.coverage.partial_files, 1);
    assert!(report
        .coverage
        .issues
        .iter()
        .any(|issue| issue.reason == "parse_error"));
    let [finding] = report.findings.as_slice() else {
        panic!("{report:?}")
    };
    assert_eq!(finding.path, "main.cpp");
    assert_eq!(finding.range.start_byte, source.find("return {};").unwrap());
    assert_eq!(
        &source[finding.range.start_byte..finding.range.end_byte],
        "return {};"
    );
}

#[test]
fn literal_status_return_with_unresolved_alias_fails_strict_coverage() {
    let (source, report) = run_with_policy(
        MIXED,
        "using Status = int; Status run(Path const& p,bool b){ if(b) throw DomainError{}; return -1; }",
        API,
        "main.cpp",
        POLICY,
        true,
    );
    assert!(report.findings.is_empty() && !report.coverage.complete);
    assert_eq!(report.summary.exit_code, 2);
    let [issue] = report.coverage.issues.as_slice() else {
        panic!("{report:?}")
    };
    assert_eq!(issue.reason, "unresolved_return_contract");
    let location = issue.location.as_ref().unwrap();
    assert_eq!(location.path, "main.cpp");
    assert_eq!(
        &source[location.range.start_byte..location.range.end_byte],
        "return -1;"
    );
}

#[test]
fn template_ids_distinguish_success_from_explicit_unexpected_in_strict_coverage() {
    for (construction, findings) in [
        ("std::expected<Value, Error>{}", 0),
        ("std::unexpected<Error>{Error{}}", 1),
        ("::std::unexpected<Error>(Error{})", 1),
    ] {
        let source = format!(
            "std::expected<Value,Error> run(Path const& p,bool b){{ if(b) throw DomainError{{}}; return {construction}; }}"
        );
        let (source, report) = run_with_policy(MIXED, &source, API, "main.cpp", POLICY, true);
        assert_eq!(report.summary.exit_code, 0, "{source}\n{report:?}");
        assert!(report.coverage.complete);
        assert_eq!(report.findings.len(), findings);
        if let Some(finding) = report.findings.first() {
            assert_eq!(finding.path, "main.cpp");
            let site = &finding.related_locations[0];
            assert_eq!(site.path, "main.cpp");
            assert_eq!(site.role, Some("error_return"));
            assert_eq!(
                &source[site.range.start_byte..site.range.end_byte],
                format!("return {construction};")
            );
        }
    }
}
