use slopjeger_core::dependencies::{IncludeGraph, Target};
use std::path::{Path, PathBuf};

fn graph(files: &[(&str, &str)]) -> IncludeGraph {
    IncludeGraph::build(
        &files
            .iter()
            .map(|(p, s)| (PathBuf::from(p), s.as_bytes()))
            .collect(),
        &["inc".into(), "other".into()],
    )
}

#[test]
fn search_order_and_original_spans() {
    let code = "// π\r\n# include \"a.h\" // local\n#include <a.h>\n";
    let g = graph(&[
        ("src/m.cpp", code),
        ("src/a.h", ""),
        ("inc/a.h", ""),
        ("other/a.h", ""),
    ]);
    let edges = g.includes(Path::new("src/m.cpp")).unwrap();
    assert_eq!(edges.len(), 2);
    assert_eq!(&code[edges[0].spelling.clone()], "\"a.h\"");
    assert_eq!(edges[0].target, Target::Resolved("src/a.h".into()));
    assert_eq!(edges[1].target, Target::Resolved("inc/a.h".into()));
    assert!(g.incomplete_files().is_empty());
}

#[test]
fn cycle_and_reverse_impact() {
    let g = graph(&[
        ("m.cpp", "#include <a.h>\n#include <a.h>\n"),
        ("inc/a.h", "#include \"b.h\"\n"),
        ("inc/b.h", "#include \"a.h\"\n"),
        ("z.cpp", ""),
    ]);
    assert_eq!(g.reachable_paths(Path::new("inc/a.h")).len(), 2);
    assert_eq!(
        g.affected_paths(Path::new("inc/b.h")),
        ["m.cpp", "inc/a.h", "inc/b.h"].map(Path::new).into()
    );
    assert_eq!(g.includes(Path::new("m.cpp")).unwrap().len(), 2);
    assert!(g.reachable_paths(Path::new("missing")).is_empty());
}

#[test]
fn no_guessing_or_snapshot_leaks() {
    let code = "/*\n#include \"x.h\"\n*/\n#include <x.h>\n#if FEATURE\n#include \"x.h\"\n#endif\n#include HEADER\n#include \"../x.h\"\n";
    let g = graph(&[("m.cpp", code), ("x.h", "")]);
    let edges = g.includes(Path::new("m.cpp")).unwrap();
    assert_eq!(edges.len(), 4);
    assert_eq!(edges[0].target, Target::Missing);
    assert_eq!(edges[1].target, Target::Conditional);
    assert_eq!(edges[2].target, Target::Unsupported);
    assert_eq!(edges[3].target, Target::Unsupported);
    assert!(g.incomplete_files().contains(Path::new("m.cpp")));
    assert_eq!(g.reachable_paths(Path::new("m.cpp")).len(), 1);
    let current = graph(&[("m.cpp", code), ("inc/x.h", "")]);
    assert_eq!(current.reachable_paths(Path::new("m.cpp")).len(), 2);
}

#[test]
fn new_header_redirects_an_unchanged_includer() {
    let main = ("src/main.cpp", "#include <api.h>\n");
    let original = ("other/api.h", "");
    let base = graph(&[main, original]);
    let current = graph(&[main, original, ("inc/api.h", "")]);
    let caller = Path::new(main.0);
    let old = Path::new(original.0);
    let new = Path::new("inc/api.h");
    assert_eq!(base.reachable_paths(caller), [caller, old].into());
    assert_eq!(current.reachable_paths(caller), [caller, new].into());
    assert!(base.affected_paths(old).contains(caller));
    assert!(!current.affected_paths(old).contains(caller));
    assert!(current.affected_paths(new).contains(caller));
}

#[test]
fn opposite_branches_cannot_establish_a_cycle() {
    let a = ("a.h", "#if FEATURE\n#include \"b.h\"\n#endif\n");
    let b = ("b.h", "#if !FEATURE\n#include \"a.h\"\n#endif\n");
    let g = graph(&[a, b]);
    assert_eq!(g.incomplete_files().len(), 2);
    for header in [a.0, b.0].map(Path::new) {
        assert_eq!(g.includes(header).unwrap()[0].target, Target::Conditional);
        assert_eq!(g.reachable_paths(header), [header].into());
        assert_eq!(g.affected_paths(header), [header].into());
    }
}

#[test]
fn final_include_without_newline_preserves_edges_and_offsets() {
    let code = "// π\r\n#include \"x.h\"";
    let g = graph(&[("m.cpp", code), ("x.h", "")]);
    let from = Path::new("m.cpp");
    let to = Path::new("x.h");
    assert!(g.incomplete_files().is_empty());
    let edge = &g.includes(from).unwrap()[0];
    assert_eq!(&code[edge.spelling.clone()], "\"x.h\"");
    assert_eq!(edge.spelling.end, code.len());
    assert!(g.reachable_paths(from).contains(to));
    assert!(g.affected_paths(to).contains(from));

    let malformed = graph(&[("m.cpp", "#include \"x.h"), ("x.h", "")]);
    assert!(malformed.incomplete_files().contains(from));
    assert!(!malformed.reachable_paths(from).contains(to));
}

#[test]
fn unsupported_include_directives_leave_coverage_incomplete() {
    let from = Path::new("m.cpp");
    for code in [
        "#include_next <x.h>\n",
        "#inc\\\nlude <x.h>\n",
        "# inc\\\r\nlude \"x.h\"\n",
    ] {
        let g = graph(&[("m.cpp", code), ("inc/x.h", "")]);
        assert!(g.incomplete_files().contains(from), "{code:?}");
        assert_eq!(g.reachable_paths(from), [from].into());
    }
    let clean = graph(&[("m.cpp", "#pragma once\n// #include_next <x.h>\n")]);
    assert!(clean.incomplete_files().is_empty());
}

#[test]
fn directory_only_spellings_never_resolve_to_files() {
    let code = "#include \"x.h/\"\n#include \"x.h/.\"\n#include <x.h/dir/..>\n";
    let g = graph(&[("m.cpp", code), ("x.h", ""), ("inc/x.h", "")]);
    let from = Path::new("m.cpp");
    assert!(g.incomplete_files().contains(from));
    let edges = g.includes(from).unwrap();
    assert_eq!(edges.len(), 3);
    assert!(edges.iter().all(|edge| edge.target == Target::Unsupported));
    assert_eq!(g.reachable_paths(from), [from].into());
    assert!(!g.affected_paths(Path::new("x.h")).contains(from));
}

#[test]
fn traversal_cannot_erase_an_unverified_intermediate_directory() {
    let code = "#include <sub/../api.h>\n#include \"../api.h\"\n";
    let graph = graph(&[
        ("src/m.cpp", code),
        ("api.h", ""),
        ("inc/api.h", ""),
        ("other/sub/witness.h", ""),
        ("other/api.h", ""),
    ]);
    let edges = graph.includes(Path::new("src/m.cpp")).unwrap();
    assert_eq!(edges[0].target, Target::Unsupported);
    assert_eq!(edges[1].target, Target::Resolved("api.h".into()));
}
