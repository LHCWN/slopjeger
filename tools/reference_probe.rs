// Built separately with rustc against the pinned Pathologist workspace.
#[path = "../crates/slopjeger-core/examples/probe/mod.rs"]
mod probe;

fn parse(source: &'static str) -> trace_cxx::ParseResult {
    trace_cxx::parse_source_with_lang(source, trace_cxx::SourceLang::Cpp).unwrap()
}

fn main() {
    probe::run(true);
}
