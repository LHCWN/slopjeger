use slopjeger_core::frontend::lookup::{Lookup, SelectedCall, Signature, Unresolved};
use slopjeger_core::frontend::preprocess::{
    Context, CoverageReason, Limits, Preprocessor, SourceSpan, TranslationUnit,
};
use slopjeger_core::models::{Contract, Model, ModelError, Provenance, Registry};
use slopjeger_core::source::{Exclusions, MemorySnapshot, Snapshot};
use std::fmt::Write;
use std::ops::Range;
use std::path::Path;
use std::time::Instant;

const API: &str = include_str!("fixtures/lookup/api.hpp");
const MAIN: &str = include_str!("fixtures/lookup/main.cpp");

fn unit(main: &str, api: Option<&str>, feature: u8) -> TranslationUnit {
    let files = [("main.cpp", Some(main)), ("api.hpp", api)];
    let snapshot = MemorySnapshot::new(
        files
            .into_iter()
            .filter_map(|(path, text)| Some((path.into(), text?.as_bytes().to_vec()))),
    )
    .unwrap();
    let inventory = snapshot
        .inventory(&Exclusions::default(), &["cpp".into(), "hpp".into()])
        .unwrap();
    let ctx = Context::new(&[], &[format!("FEATURE={feature}")]).unwrap();
    Preprocessor::new(&snapshot, &inventory).run(Path::new("main.cpp"), &ctx, Limits::default())
}

fn span(text: &str, needle: &str) -> Range<usize> {
    let start = text
        .find(needle)
        .unwrap_or_else(|| panic!("missing {needle:?} in {text}"));
    start..start + needle.len()
}

fn assert_span(origin: &SourceSpan, path: &str, text: &str, expected: &str) {
    assert_eq!(&*origin.path, Path::new(path));
    assert_eq!(origin.bytes, span(text, expected));
    assert_eq!(&text[origin.bytes.clone()], expected);
}

fn call(unit: &TranslationUnit, text: &str) -> Result<SelectedCall, Unresolved> {
    Lookup::new(unit)?.resolve_call(span(unit.text(), text))
}

fn status_signature(name: &str, parameter: &str) -> Signature {
    Signature {
        name: name.into(),
        parameters: vec![parameter.into()],
        result: "int".into(),
    }
}

#[test]
fn selects_the_active_overload_and_maps_its_macro_and_declaration() {
    for (feature, result, contract) in [
        (1, "std::expected<Value, Error>", Contract::Expected),
        (0, "std::optional<Value>", Contract::Optional),
    ] {
        let unit = unit(MAIN, Some(API), feature);
        let call = call(&unit, "io::open(path)").unwrap();
        assert_eq!(
            call.declaration.signature,
            Signature {
                name: "io::open".into(),
                parameters: vec!["Path const&".into(), "int".into()],
                result: result.into(),
            }
        );
        assert_eq!(
            Registry::default().classify(&call),
            Some(Model {
                contract,
                provenance: Provenance::StandardLibrary
            })
        );
        let expansion = call.origin.expansion.as_ref().unwrap();
        assert_eq!(expansion.name, "OPEN");
        assert_span(&expansion.invocation, "main.cpp", MAIN, "OPEN(path)");
        assert_span(
            expansion.replacement.as_ref().unwrap(),
            "main.cpp",
            MAIN,
            "io::open(x)",
        );
        assert!(call.origin.spelling.is_none());
        assert_span(
            call.declaration.origin.spelling.as_ref().unwrap(),
            "api.hpp",
            API,
            &format!("{result} open(Path const&, int = 0);"),
        );
        assert_span(&unit.includes[0].literal, "main.cpp", MAIN, "\"api.hpp\"");
        assert_eq!(unit.includes[0].target, Path::new("api.hpp"));
    }
}

#[test]
fn matches_configured_status_only_on_the_selected_signature() {
    let statuses = Registry::new([(
        status_signature("::io::open", "const char *"),
        Contract::Status { success: 0 },
    )])
    .unwrap();
    let fixture = unit(MAIN, Some(API), 1);
    let status = call(&fixture, "::io::open(name)").unwrap();
    assert_eq!(
        statuses.classify(&status),
        Some(Model {
            contract: Contract::Status { success: 0 },
            provenance: Provenance::Configured,
        })
    );
    assert_span(
        status.origin.spelling.as_ref().unwrap(),
        "main.cpp",
        MAIN,
        "::io::open(name)",
    );
    assert_span(
        status.declaration.origin.spelling.as_ref().unwrap(),
        "api.hpp",
        API,
        "int open(char const*);",
    );

    let other = call(&fixture, "other::open(name)").unwrap();
    assert_eq!(statuses.classify(&other), None);
    let builtin = call(&fixture, "io::open(path)").unwrap();
    let override_model =
        Registry::new([(builtin.declaration.signature.clone(), Contract::Optional)]).unwrap();
    assert_eq!(
        override_model.classify(&builtin),
        Some(Model {
            contract: Contract::Optional,
            provenance: Provenance::Configured,
        })
    );
    let different = API.replace("open(char const*)", "open(char*)");
    let caller = MAIN.replace("const char* name", "char* name");
    let selected = call(&unit(&caller, Some(&different), 1), "::io::open(name)").unwrap();
    assert_eq!(selected.declaration.signature.parameters, ["char*"]);
    assert_eq!(statuses.classify(&selected), None);

    let receiver = "struct Device { int open(const char*); };\nvoid f(Device& d, const char* name) { d.open(name); }";
    assert_eq!(
        call(&unit(receiver, None, 1), "d.open(name)"),
        Err(Unresolved::UnsupportedSyntax),
    );
}

#[test]
fn model_validation_normalizes_equivalent_spellings_and_rejects_conflicts() {
    let signature = status_signature("io::open", "char const*");
    let conflict = Registry::new([
        (signature.clone(), Contract::Status { success: 1 }),
        (
            status_signature("::io::open", "const char *"),
            Contract::Status { success: 0 },
        ),
    ]);
    assert_eq!(
        conflict.unwrap_err(),
        ModelError::ConflictingContracts(signature)
    );
    let by_value = status_signature("io::open", "int");
    let conflict = Registry::new([
        (by_value.clone(), Contract::Status { success: 1 }),
        (
            status_signature("io::open", "int const"),
            Contract::Status { success: 0 },
        ),
    ]);
    assert_eq!(
        conflict.unwrap_err(),
        ModelError::ConflictingContracts(by_value)
    );

    let invalid = status_signature("io::open", "char* p = nullptr");
    assert_eq!(
        Registry::new([(invalid.clone(), Contract::Optional)]).unwrap_err(),
        ModelError::InvalidSignature(invalid)
    );
    let invalid = Signature {
        result: "bool".into(),
        ..status_signature("io::open", "int")
    };
    assert_eq!(
        Registry::new([(invalid.clone(), Contract::Status { success: 2 })]).unwrap_err(),
        ModelError::InvalidStatus(invalid)
    );
}

#[test]
fn mixed_candidates_or_missing_inputs_cannot_select_a_model() {
    let competing = API.replace(
        "std::expected<Value, Error> open(Path const&, int = 0);",
        "std::expected<Value, Error> open(Path const&, int = 0);\nstd::optional<Value> open(Path const&);",
    );
    let Err(Unresolved::Candidates(candidates)) =
        call(&unit(MAIN, Some(&competing), 1), "io::open(path)")
    else {
        panic!("expected competing declarations");
    };
    assert_eq!(candidates.len(), 2);
    assert_eq!(
        candidates[0].signature.result,
        "std::expected<Value, Error>"
    );
    assert_eq!(candidates[1].signature.result, "std::optional<Value>");

    assert!(matches!(
        Lookup::new(&unit(MAIN, None, 1)),
        Err(Unresolved::Preprocessing(CoverageReason::MissingInclude))
    ));
    let no_default = API.replace("int = 0", "int");
    assert_eq!(
        call(&unit(MAIN, Some(&no_default), 1), "io::open(path)"),
        Err(Unresolved::NoCandidate)
    );
    let unsupported = API.replace(
        "int open(char const*);",
        "template<class T> int open(T const&);",
    );
    assert_eq!(
        call(&unit(MAIN, Some(&unsupported), 1), "io::open(path)"),
        Err(Unresolved::UnsupportedCandidate)
    );
    let from_alias = MAIN
        .replace("Path const& path", "Alias const& path")
        .replace("void read_path", "using Alias = Path;\nvoid read_path");
    assert_eq!(
        call(&unit(&from_alias, Some(API), 1), "io::open(path)"),
        Err(Unresolved::UnknownArgument)
    );
    let nested_std = API.replace(
        "namespace io {",
        "namespace io { namespace std { template<class T, class E> struct expected {}; }",
    );
    assert_eq!(
        call(&unit(MAIN, Some(&nested_std), 1), "io::open(path)"),
        Err(Unresolved::UnsupportedCandidate)
    );
}

#[test]
fn local_shadows_abstain_and_unrelated_parse_errors_leave_the_call_analyzable() {
    let shadow = MAIN.replace("{ OPEN(path); }", "{ char path = 'x'; OPEN(path); }");
    assert_eq!(
        call(&unit(&shadow, Some(API), 1), "io::open(path)"),
        Err(Unresolved::UnknownArgument)
    );
    let recovered = MAIN.replace(
        "void read_path",
        "void broken() { int value = ; }\nvoid read_path",
    );
    let recovered = unit(&recovered, Some(API), 1);
    assert!(Lookup::new(&recovered)
        .unwrap()
        .tree()
        .root_node()
        .has_error());
    assert!(call(&recovered, "io::open(path)").is_ok());
}

#[test]
fn a_redeclaration_can_change_which_overloads_accept_the_call() {
    let api = "struct Path {};
namespace io {
    int open(Path const&);
    int open(Path const&, int);
}
";
    let main = "#include \"api.hpp\"
int io::open(Path const&, int = 0) { return 0; }
void read(Path const& path) { io::open(path); }
";
    let call_text = "io::open(path)";
    assert_eq!(
        call(&unit(main, Some(api), 1), call_text),
        Err(Unresolved::UnsupportedCandidate)
    );
    let without_default = main.replace("int io::open(Path const&, int = 0) { return 0; }\n", "");
    assert!(call(&unit(&without_default, Some(api), 1), call_text).is_ok());
}

#[test]
fn callback_parameters_cannot_match_scalar_signatures() {
    let api = "namespace io { int open(int cb(int)); }";
    let callback_caller = "#include \"api.hpp\"\nvoid read(int cb(int)) { io::open(cb); }";
    assert_eq!(
        call(&unit(callback_caller, Some(api), 1), "io::open(cb)"),
        Err(Unresolved::UnknownArgument)
    );
    let scalar_caller = "#include \"api.hpp\"\nvoid read(int value) { io::open(value); }";
    let api = "namespace io { int open(int cb(int)); int open(int); }";
    assert_eq!(
        call(&unit(scalar_caller, Some(api), 1), "io::open(value)"),
        Err(Unresolved::UnsupportedCandidate)
    );
}

#[test]
fn redeclarations_accumulate_defaults_before_overload_selection() {
    let api = "namespace io {
    bool open(int, int, int = 0);
    bool open(int, int = 0, int);
    int open(int);
}";
    let main = "#include \"api.hpp\"\nvoid read(int value) { io::open(value); }";
    let Err(Unresolved::Candidates(choices)) = call(&unit(main, Some(api), 1), "io::open(value)")
    else {
        panic!("expected the redeclared overload to compete");
    };
    assert_eq!(choices.len(), 2);
    assert_eq!(choices[0].signature.parameters, ["int", "int", "int"]);
    assert_eq!(choices[1].signature.parameters, ["int"]);

    let api = api.replace(
        "int open(int);",
        "bool open(int x, int, int) { return x != 0; }\n    double open(double, double);",
    );
    let selected = call(&unit(main, Some(&api), 1), "io::open(value)").unwrap();
    assert_eq!(
        selected.declaration.signature.parameters,
        ["int", "int", "int"]
    );
    assert_span(
        selected.declaration.origin.spelling.as_ref().unwrap(),
        "api.hpp",
        &api,
        "bool open(int, int, int = 0);",
    );
}

#[test]
fn an_unnamed_void_parameter_is_an_empty_parameter_list() {
    let main = "#include \"api.hpp\"\nvoid read() { io::open(); }";
    let api = "namespace io { bool open(void); int open(int = 0); }";
    let Err(Unresolved::Candidates(choices)) = call(&unit(main, Some(api), 1), "io::open()") else {
        panic!("expected both overloads to accept a zero-argument call");
    };
    assert_eq!(choices.len(), 2);
    assert!(choices[0].signature.parameters.is_empty());
    assert_eq!(choices[0].signature.result, "bool");

    let api = "namespace io { bool open(void); bool open() { return true; } }";
    let selected = call(&unit(main, Some(api), 1), "io::open()").unwrap();
    assert!(selected.declaration.signature.parameters.is_empty());
    assert_eq!(selected.declaration.signature.result, "bool");
}

#[test]
fn an_unrelated_out_of_line_definition_does_not_affect_the_overload_set() {
    let api = "namespace io { int open(int); }
namespace other { bool open(int); }
bool other::open(int value) { return value != 0; }";
    let main = "#include \"api.hpp\"\nvoid read(int value) { io::open(value); }";
    let selected = call(&unit(main, Some(api), 1), "io::open(value)").unwrap();
    assert_eq!(
        selected.declaration.signature,
        status_signature("io::open", "int")
    );
    assert_span(
        selected.declaration.origin.spelling.as_ref().unwrap(),
        "api.hpp",
        api,
        "int open(int);",
    );

    let nested_api = "namespace service {
    namespace io { int open(int); }
    namespace other { bool open(int); }
    bool other::open(int value) { return value != 0; }
}";
    let main = main.replace("io::open(value)", "service::io::open(value)");
    let selected = call(
        &unit(&main, Some(nested_api), 1),
        "service::io::open(value)",
    )
    .unwrap();
    assert_eq!(
        selected.declaration.signature,
        status_signature("service::io::open", "int")
    );
}

#[test]
fn recovered_initializers_do_not_hide_unrelated_bindings() {
    let api = "int global_value = (1 + );
namespace io {
    int namespace_value = (1 + );
    int open(int);
}";
    let main = "#include \"api.hpp\"\nvoid read(int value) {
    int local_value = (1 + );
    io::open(value);
}";
    let fixture = unit(main, Some(api), 1);
    assert!(Lookup::new(&fixture)
        .unwrap()
        .tree()
        .root_node()
        .has_error());
    assert!(call(&fixture, "io::open(value)").is_ok());

    let shadow = main.replace("int local_value", "int value");
    assert_eq!(
        call(&unit(&shadow, Some(api), 1), "io::open(value)"),
        Err(Unresolved::UnknownArgument)
    );
    let unknown_binding = main.replace("int local_value = (1 + );", "int local_value = ;");
    assert_eq!(
        call(&unit(&unknown_binding, Some(api), 1), "io::open(value)"),
        Err(Unresolved::UnsupportedSyntax)
    );
    let missing_delimiter = main.replace("(1 + )", "(1");
    assert_eq!(
        call(&unit(&missing_delimiter, Some(api), 1), "io::open(value)"),
        Err(Unresolved::UnsupportedSyntax)
    );
}

#[test]
fn by_value_pointer_parameters_drop_only_the_top_level_const() {
    let api = "namespace io { int open(char const* const); }";
    let main = "#include \"api.hpp\"\nvoid read(char const* const value) { io::open(value); }";
    let selected = call(&unit(main, Some(api), 1), "io::open(value)").unwrap();
    assert_eq!(selected.declaration.signature.parameters, ["char const*"]);

    let statuses = Registry::new([(
        status_signature("io::open", "  const char * const  "),
        Contract::Status { success: 0 },
    )])
    .unwrap();
    assert_eq!(
        statuses.classify(&selected),
        Some(Model {
            contract: Contract::Status { success: 0 },
            provenance: Provenance::Configured,
        })
    );
    let mutable_pointee = "namespace io { int open(char* const); }";
    let main = main.replace("char const*", "char*");
    let selected = call(&unit(&main, Some(mutable_pointee), 1), "io::open(value)").unwrap();
    assert_eq!(statuses.classify(&selected), None);
}

#[test]
fn configured_type_spelling_cannot_change_the_parse_wrapper() {
    for invalid in [
        status_signature("io::open", "int); //"),
        status_signature("io::open", "int [1]"),
        Signature {
            result: "int); //".into(),
            ..status_signature("io::open", "int")
        },
    ] {
        assert_eq!(
            Registry::new([(invalid.clone(), Contract::Status { success: 0 })]).unwrap_err(),
            ModelError::InvalidSignature(invalid)
        );
    }
}

#[test]
fn ellipsis_in_a_default_or_comment_does_not_make_a_function_variadic() {
    let main = "#include \"api.hpp\"\nvoid read(int value) { io::open(value); }";
    let api = "namespace io { int open(int /* ... */, char const* message = \"...\"); }";
    let selected = call(&unit(main, Some(api), 1), "io::open(value)").unwrap();
    assert_eq!(
        selected.declaration.signature.parameters,
        ["int", "char const*"]
    );

    let variadic = "namespace io { int open(int, ...); }";
    assert_eq!(
        call(&unit(main, Some(variadic), 1), "io::open(value)"),
        Err(Unresolved::UnsupportedCandidate)
    );
}

#[test]
fn model_registry_normalizes_a_sole_void_parameter() {
    let fixture = unit(
        "namespace io { int open(void); }\nvoid read() { io::open(); }",
        None,
        1,
    );
    let selected = call(&fixture, "io::open()").unwrap();
    let void_signature = status_signature("io::open", " void ");
    let contract = Contract::Status { success: 0 };
    let registry = Registry::new([(void_signature.clone(), contract)]).unwrap();
    assert_eq!(
        registry.classify(&selected),
        Some(Model {
            contract,
            provenance: Provenance::Configured
        })
    );
    assert_eq!(
        Registry::new([
            (void_signature.clone(), contract),
            (
                selected.declaration.signature.clone(),
                Contract::Status { success: 1 }
            ),
        ])
        .unwrap_err(),
        ModelError::ConflictingContracts(selected.declaration.signature)
    );

    let mut mixed = void_signature;
    mixed.parameters.push("int".into());
    assert_eq!(
        Registry::new([(mixed.clone(), contract)]).unwrap_err(),
        ModelError::InvalidSignature(mixed)
    );
}

#[test]
fn scoped_enumerators_do_not_enter_the_surrounding_scope() {
    let main = "#include \"api.hpp\"\nvoid read(int value) {
    enum class Local { io } local;
    io::open(value);
}";
    let api = "namespace io {
    enum class State { open } state;
    enum struct Second { open };
    int open(int);
}";
    let selected = call(&unit(main, Some(api), 1), "io::open(value)").unwrap();
    assert_span(
        selected.declaration.origin.spelling.as_ref().unwrap(),
        "api.hpp",
        api,
        "int open(int);",
    );
    let unscoped = api.replace("enum class State", "enum State");
    assert_eq!(
        call(&unit(main, Some(&unscoped), 1), "io::open(value)"),
        Err(Unresolved::UnsupportedCandidate)
    );
    let unscoped = main.replace("enum class Local", "enum Local");
    assert_eq!(
        call(&unit(&unscoped, Some(api), 1), "io::open(value)"),
        Err(Unresolved::UnsupportedSyntax)
    );
}

#[test]
fn configured_type_spellings_reject_storage_class_specifiers() {
    for spelling in ["static int", "extern int"] {
        let contract = Contract::Status { success: 0 };
        let parameter = status_signature("io::open", spelling);
        let result = Signature {
            result: spelling.into(),
            ..status_signature("io::open", "int")
        };
        for invalid in [parameter, result] {
            assert_eq!(
                Registry::new([(invalid.clone(), contract)]).unwrap_err(),
                ModelError::InvalidSignature(invalid)
            );
        }
    }
    let api = "namespace io { static int open(int value) { return value; } }";
    let main = "#include \"api.hpp\"\nvoid read(int value) { io::open(value); }";
    assert!(call(&unit(main, Some(api), 1), "io::open(value)").is_ok());
}

#[test]
fn indexed_lookup_respects_namespace_reopenings_and_visibility_at_each_call() {
    let source = "namespace io { int open(int); }
namespace other { int open(int); }
void first(int a) { io::open(a); }
namespace io { bool open(int, int = 0); }
void second(int b) { io::open(b); }
namespace io { namespace { int unknown(); } }
void third(int c) { io::open(c); }
void fourth(int d) { other::open(d); }";
    let fixture = unit(source, None, 1);
    let lookup = Lookup::new(&fixture).unwrap();
    let resolve = |text| lookup.resolve_call(span(fixture.text(), text));

    assert!(resolve("io::open(a)").is_ok());
    let Err(Unresolved::Candidates(candidates)) = resolve("io::open(b)") else {
        panic!("expected the reopened namespace to add an overload");
    };
    assert_eq!(candidates[0].signature.result, "int");
    assert_eq!(candidates[1].signature.result, "bool");
    assert_eq!(
        resolve("io::open(c)"),
        Err(Unresolved::UnsupportedCandidate)
    );
    assert!(resolve("other::open(d)").is_ok());
    assert!(resolve("io::open(a)").is_ok());
}

#[test]
fn resolves_a_large_record_overload_set() {
    let count = 2000;
    let mut source = String::new();
    for index in 0..count {
        writeln!(source, "struct T{index}{{}};").unwrap();
    }
    source.push_str("namespace io {\n");
    for index in 0..count {
        writeln!(source, "int open(T{index});").unwrap();
    }
    let ty = format!("T{}", count - 1);
    writeln!(source, "}}\nvoid read({ty} value) {{ io::open(value); }}").unwrap();

    let fixture = unit(&source, None, 1);
    let lookup = Lookup::new(&fixture).unwrap();
    let bytes = span(fixture.text(), "io::open(value)");
    for pass in ["first", "repeated"] {
        let start = Instant::now();
        let selected = lookup.resolve_call(bytes.clone()).unwrap();
        let elapsed = start.elapsed();
        assert_eq!(selected.declaration.signature.parameters, [ty.as_str()]);
        assert_span(
            selected.declaration.origin.spelling.as_ref().unwrap(),
            "main.cpp",
            &source,
            &format!("int open({ty});"),
        );
        eprintln!(
            "{count} overloads, {} bytes, {pass} lookup: {elapsed:?}",
            source.len()
        );
    }
}

#[test]
fn local_scope_index_respects_lookup_barriers_when_queried_out_of_order() {
    let source = r#"
#include "api.hpp"
void read(Path const& path, const char* name) {
    ::io::open(path);
    using io::open;
    ::io::open(name);
}
"#;
    let unit = unit(source, Some(API), 1);
    let lookup = Lookup::new(&unit).unwrap();
    assert_eq!(
        lookup.resolve_call(span(unit.text(), "::io::open(name)")),
        Err(Unresolved::UnsupportedSyntax),
    );
    let early = lookup
        .resolve_call(span(unit.text(), "::io::open(path)"))
        .unwrap();
    assert_eq!(
        early.declaration.signature.result,
        "std::expected<Value, Error>"
    );
}
