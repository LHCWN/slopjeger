# M1a · Source-only syntax preview

[Documentation](../README.md) · [Exit criteria](../plans/foundation.md) · [Rules](../rules/syntax-preview.md)

| Package | Delivered evidence |
| --- | --- |
| 1a.1 Foundation | Installable CLI, in-memory and filesystem scans, root policy, exclusions and byte budgets. Tests cover Unicode, CRLF, invalid bytes, symlinks, empty and restricted scans, and exact provider parity. |
| 1a.2 Vertical slice | The standalone branch-clone fixture produces one diagnostic with both branch locations. Its changed-literal and suppression variants pass. The three unused stage counters are zero. |
| 1a.3 Syntax preview | Five rule fixture sets, byte-identical one- and four-worker JSON, a versioned schema and five golden reports. The synthetic eligible-rule fixture exercises exit 1 and verifies exit 2 takes precedence. |

## Reproduce from the repository root

```sh
cargo test --workspace --locked
cargo fmt --all --check
cargo clippy --workspace --locked --all-targets --all-features -- -D warnings
cargo tree --locked --target all -e normal,build,dev
cargo tree --locked -e features
python3 tools/validate-report-schema.py  # requires jsonschema
```

The locked dependency and feature trees contain no Pathologist or SQLite crates. The source-copy boundary remains as described in [the M0 inventory](../architecture/pathologist.md).

Run the binary from a scratch directory with the runtime PATH empty. The fixture has one C++ file and no project metadata.

```sh
cargo build --locked -p slopjeger-cli
binary="$PWD/target/debug/slopjeger"
fixtures="$PWD/crates/slopjeger-cli/tests/fixtures"
demo="$(mktemp -d)"
cp "$fixtures/branch-clone/main.cpp" "$demo/main.cpp"
(cd "$demo" && env -i PATH= "$binary" check . --only bug.branch-clone --format json) > "$demo/report.json"
cmp "$demo/report.json" "$fixtures/golden/advisory.json"
```

The report contains one `bug.branch-clone` finding on `main.cpp` at bytes `30..97`, with related ranges `41..66` and `72..97`. The command exits 0. Replacing the source with [the suppression variant](../../crates/slopjeger-cli/tests/fixtures/branch-clone/suppressed.txt) gives exit 0 and an audited match. Selecting `bug.typo` instead gives exit 2 and a structured error.

[Clean JSON](../../crates/slopjeger-cli/tests/fixtures/golden/clean.json) · [Advisory JSON](../../crates/slopjeger-cli/tests/fixtures/golden/advisory.json) · [Suppressed JSON](../../crates/slopjeger-cli/tests/fixtures/golden/suppressed.json) · [Failure JSON](../../crates/slopjeger-cli/tests/fixtures/golden/failure.json) · [Synthetic blocking JSON](../../crates/slopjeger-cli/tests/fixtures/golden/blocking.json)

The current CLI tests verify that implicit selection, `profile = "default"` and `--profile default` produce identical reports. They also verify that `rules` lists IDs in namespace order and each listed ID resolves through `explain`. [CLI integration tests](../../crates/slopjeger-cli/tests/cli.rs) · [Current profile and rule names](../configuration.md)

## Validation status

The workspace passed 33 tests on Linux x86-64 with Rust 1.90.0 and 1.95.0, and 32 on Windows x86-64 MSVC with Rust 1.99.1. A Linux source copy installed with the locked dependencies and passed the three standalone golden checks with PATH empty. The Windows CLI and both frontend probes also ran with PATH empty. Formatting, Clippy and schema validation passed on Linux.

The hosted workflow for this increment targeted both platforms with stable Rust and Rust 1.90.0. Hosted CI evidence for the increment remains pending. [Current workflow](../../.github/workflows/parser.yml)

## Development corpus

The release CLI scanned the 174 C++ implementation files in the pinned LLVM Support development corpus with one worker. Three fresh processes emitted identical JSON and took 0.93–0.98 seconds, with a peak of 106,792 KiB RSS. It fully analyzed 88 files and partially analyzed 86. The coverage report recorded 66 files with conditional regions and 50 with parse errors, with some files in both groups. The scan returned no findings and skipped no files. This run measures the current syntax subset and does not establish rule precision. [Corpus manifest](../../benchmarks/corpora.toml)

## Current scope

The preview skips conditional regions, including code enclosed by conventional header guards, and reports affected files as partially analyzed. It also reports parser recovery, invalid UTF-8, and source files exceeding the per-file budget. The eligible file and byte totals partition into fully analyzed, partially analyzed, and skipped input. Conditional context, cross-file macro and symbol lookup, and history-stable finding identities remain scheduled for later milestones. The five rules stay advisory pending precision evaluation.
