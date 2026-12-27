//! Run the M0.3 snapshot experiment without a compiler, Git or filesystem lookups.
mod semantic;
use semantic::{analyze, Contract, Unknown};
use std::{collections::BTreeMap, path::Path};

const API: &str = include_str!("semantic/api.hpp");
const MAIN: &str = include_str!("semantic/main.cpp");

fn probe(main: &str, header: Option<&str>) -> Result<semantic::Evidence, Unknown> {
    let mut files = BTreeMap::from([("main.cpp".into(), main.as_bytes())]);
    if let Some(text) = header {
        files.insert("api.hpp".into(), text.as_bytes());
    }
    analyze(&files, Path::new("main.cpp"))
}

fn main() {
    let selected = probe(MAIN, Some(API)).unwrap();
    println!("{selected:#?}");
    assert_eq!(selected.contract, Contract::ExpectedLike);
    assert_eq!(&MAIN[selected.include], "\"api.hpp\"");
    assert_eq!(selected.header, Path::new("api.hpp"));
    assert_eq!(&MAIN[selected.invocation], "OPEN(path)");
    assert_eq!(&API[selected.spelling], "io::open(x)");
    assert_eq!(
        &API[selected.declaration],
        "Result open(Path const&, int = 0);"
    );
    let text = MAIN.replace("Path const&", "const char*");
    let status = probe(&text, Some(API)).unwrap();
    println!("{status:#?}");
    assert_eq!(status.contract, Contract::ZeroIsSuccess);
    assert_eq!(&API[status.declaration], "int open(const char*);");
    let ambiguous = API.replace("namespace io {", "namespace io { int open(Path const&);");
    for (header, reason) in [
        (None, Unknown::MissingHeader),
        (Some(ambiguous.as_str()), Unknown::Ambiguous),
    ] {
        let actual = probe(MAIN, header).unwrap_err();
        println!("abstain: {actual:?}");
        assert_eq!(actual, reason);
    }
}

#[test]
fn snapshot_overloads_and_witnesses() {
    main();
}

#[test]
fn model_requires_complete_identity() {
    for header in [
        API.replace("io::open(x)", "other::open(x)"),
        API.replace("Result open", "int open"),
    ] {
        assert_eq!(probe(MAIN, Some(&header)), Err(Unknown::Unmodeled));
    }
    let required = API.replace("int = 0", "int");
    assert_eq!(probe(MAIN, Some(&required)), Err(Unknown::NoCandidate));
}

#[test]
fn unsupported_inputs_cannot_select_a_model() {
    for source in [
        MAIN.replace("Path const&", "auto"),
        MAIN.replace("OPEN(path)", "OPEN(other)"),
    ] {
        assert_eq!(probe(&source, Some(API)), Err(Unknown::UnresolvedArgument));
    }
    for header in [
        API.replace("io::open(x)", "io::open(x ## suffix)"),
        API.replace("io::open(x)", "io::open(convert(x))"),
        API.replace("struct Path {};", ""),
        API.replace("OPEN(x)", "OPEN(x, ...)"),
    ] {
        assert_eq!(probe(MAIN, Some(&header)), Err(Unknown::Unsupported));
    }
}

#[test]
fn renamed_macro_and_crlf_preserve_both_origins() {
    let change = |s: &str| {
        s.replace("OPEN", "LOAD_FILE")
            .replace("\r\n", "\n")
            .replace('\n', "\r\n")
    };
    let api = change(API);
    let caller = change(MAIN);
    let evidence = probe(&caller, Some(&api)).unwrap();
    assert_eq!(&caller[evidence.invocation], "LOAD_FILE(path)");
    assert_eq!(&api[evidence.spelling], "io::open(x)");
    assert_eq!(
        &api[evidence.declaration],
        "Result open(Path const&, int = 0);"
    );
}
