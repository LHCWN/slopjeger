//! Self-contained M0 fixture runner. The reference driver uses the same cases.
mod probe;

struct RawParse {
    tree: tree_sitter::Tree,
    source: &'static str,
}

fn parse(source: &'static str) -> RawParse {
    RawParse {
        tree: slopjeger_core::frontend::parse_cpp(source.as_bytes()).expect("parser unavailable"),
        source,
    }
}

fn main() {
    probe::run(false);
}

#[test]
fn original_spans_and_recovery() {
    probe::run(false);
}
