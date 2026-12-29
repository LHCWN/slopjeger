//! Measure cumulative M1c stages in separate release processes.
use slopjeger_core::config::{Overrides, Settings};
use slopjeger_core::engine::{scan, ScanOptions};
use slopjeger_core::frontend::lookup::Lookup;
use slopjeger_core::frontend::parse_cpp;
use slopjeger_core::frontend::preprocess::{Context, Limits, Preprocessor};
use slopjeger_core::rules;
use slopjeger_core::source::{Exclusions, MemorySnapshot, Snapshot};
use std::fmt::Write;
use std::hint::black_box;

fn main() {
    let stage = std::env::args()
        .nth(1)
        .expect("raw, preprocess, parse, lookup, syntax or all");
    let mut entry = include_str!("../tests/fixtures/local/main.cpp").to_owned();
    entry.push_str("\nstd::optional<Value> repeated(Path const& path) {\n");
    for index in 0..32 {
        writeln!(
            entry,
            "auto r{index} = OPEN(path); if (!r{index}) return {{}};"
        )
        .unwrap();
    }
    entry.push_str("return {};\n}\n");
    let mut files: Vec<_> = (0..128)
        .map(|index| {
            (
                format!("entry-{index}.cpp").into(),
                entry.as_bytes().to_vec(),
            )
        })
        .collect();
    files.push((
        "api.hpp".into(),
        include_bytes!("../tests/fixtures/local/api.hpp").to_vec(),
    ));
    files.push((
        "gtest.cpp".into(),
        include_bytes!("../tests/fixtures/local/gtest.cpp").to_vec(),
    ));
    let snapshot = MemorySnapshot::new(files).unwrap();
    let inventory = snapshot
        .inventory(&Exclusions::default(), &["cpp".into(), "hpp".into()])
        .unwrap();

    if matches!(stage.as_str(), "syntax" | "all") {
        let only = if stage == "all" {
            rules::catalog()
                .iter()
                .map(|rule| rule.id.to_owned())
                .collect()
        } else {
            Vec::new()
        };
        let settings = Settings::new(
            include_str!("../tests/fixtures/local/policy.toml"),
            "",
            Overrides {
                only,
                ..Overrides::default()
            },
        )
        .unwrap();
        let report = scan(&snapshot, &settings, ScanOptions::default());
        assert!(report.coverage.complete);
        let output = serde_json::to_vec(&report).unwrap();
        println!(
            "{} findings, {} report bytes",
            report.summary.findings,
            black_box(output).len()
        );
        return;
    }

    let preprocessor = Preprocessor::new(&snapshot, &inventory);
    let context = Context::new(&[], &[]).unwrap();
    let mut resolved = 0;
    for entry in &inventory.files {
        if stage == "raw" {
            black_box(parse_cpp(&snapshot.read(entry).unwrap()).unwrap());
            continue;
        }
        let unit = preprocessor.run(&entry.path, &context, Limits::default());
        assert!(unit.is_complete());
        match stage.as_str() {
            "preprocess" => {
                black_box(unit);
            }
            "parse" => {
                black_box(unit.parse().unwrap());
            }
            "lookup" => {
                let lookup = Lookup::new(&unit).unwrap();
                for (start, spelling) in unit.text().match_indices("io::open(path)") {
                    black_box(lookup.resolve_call(start..start + spelling.len()).unwrap());
                    resolved += 1;
                }
            }
            _ => panic!("unknown stage {stage}"),
        }
    }
    println!(
        "{} eligible files, {} bytes, {resolved} resolved calls",
        inventory.files.len(),
        inventory.files.iter().map(|entry| entry.size).sum::<u64>()
    );
}
