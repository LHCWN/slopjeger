# Contributing to SlopJeger

## Set up the workspace

Install Rust with rustup. The minimum supported version is 1.95.0. A C/C++ build toolchain is needed to compile the Tree-sitter grammar. The Linux and Windows CI jobs each test stable Rust and Rust 1.95.0. The Windows jobs use MSVC. Python 3 and `jsonschema` are needed for the report schema check.

From the repository root, build and exercise the CLI with a tracked fixture.

```sh
cargo build --locked -p slopjeger-cli
cargo run --locked -p slopjeger-cli -- check --root crates/slopjeger-cli/tests/fixtures/branch-clone . --only bug.branch-clone --format json
cargo run --locked -p slopjeger-cli -- rules
cargo run --locked -p slopjeger-cli -- explain bug.branch-clone
```

The branch-clone fixture should report one advisory finding and exit 0. Exit 1 is reserved for eligible blocking findings and exit 2 signals a failed operation or an invalid request. See [diagnostics and exit codes](docs/diagnostics.md).

## Choose and verify a change

1. Find the relevant work package and its pass condition in the [roadmap](docs/plans/roadmap.md). Follow the linked architecture notes for contracts such as source origins, context identity and graph edge evidence.
2. Add a small fixture that demonstrates the behavior and a nearby control that would catch overmatching. Keep source fixtures self-contained. Use a memory snapshot for focused frontend cases, and cover the filesystem provider when discovery, exclusions or byte parity can affect the result.
3. Run the nearest test target while iterating. Exercise the CLI for changes that affect commands, policy, suppressions, coverage, report fields or exit status.
4. Update the relevant rule page, configuration reference or validation report along with changes to a user-visible contract. Include the reproduction command and the remaining limitations when reporting milestone evidence.

| Area | Focused command |
| --- | --- |
| Raw parsing and origin records | `cargo test --locked -p slopjeger-core --test frontend` |
| Include graph | `cargo test --locked -p slopjeger-core --test dependencies` |
| Preprocessing contexts and source maps | `cargo test --locked -p slopjeger-core --test preprocess` |
| Qualified call lookup and models | `cargo test --locked -p slopjeger-core --test lookup` |
| Local error paths, discarded results and stubs | `cargo test --locked -p slopjeger-core --test local` |
| Preview rules | `cargo test --locked -p slopjeger-core --test syntax` |
| CLI, suppressions and JSON goldens | `cargo test --locked -p slopjeger-cli --test cli` |
| Standalone frontend probes | `cargo test --locked -p slopjeger-core --example parser_probe --example semantic_probe` |

When editing a rule, assert the diagnostic ID, exact range, related evidence and expected confidence. Include a legitimate negative and an abstention case. Use the [test strategy](docs/validation/testing.md) for the full shipped-rule acceptance matrix. For CLI contract changes, inspect the JSON diff and keep changes to the [goldens](crates/slopjeger-cli/tests/fixtures/golden/) and [schema](docs/schemas/check-report-v1.schema.json) in sync.

## Add a rule or report a recurring mistake

1. Describe what repeats, the expected behavior and a legitimate exception. Link independent occurrences when available. Supply a minimized C++ example and a case where the analyzer lacks enough evidence. For public submissions, use synthetic or authorized examples.
2. Check the [rule catalog](docs/rules/catalog.md) for a matching rule. Add a regression fixture when an existing check should already cover the pattern. Choose an ID by the kind of issue and keep profile membership a separate policy decision.
3. Today, a new check uses the compiled Rust catalog and the existing fixture workflow. When a check needs a new C++ fact, keep the extractor reusable and exercise it with independently specified policies. M5 will add typed rule declarations over reusable matchers, a pack validator and a local pinning workflow. [Rule interface](docs/architecture/rule-api.md) · [Planned authoring example](docs/plans/rule-extension.md#add-a-local-rule-and-share-it)

## Run the quality gates

```sh
cargo test --workspace --locked
cargo fmt --all --check
cargo clippy --workspace --all-targets --all-features --locked -- -D warnings
python3 tools/validate-report-schema.py
git diff --check
```

To reproduce the Python check with CI's package version in an isolated POSIX environment, create a virtual environment and run the validator with its interpreter.

```sh
validation_env="$(mktemp -d)"
python3 -m venv "$validation_env"
"$validation_env/bin/python" -m pip install jsonschema==4.23.0
"$validation_env/bin/python" tools/validate-report-schema.py
```

Pass `--sarif-schema /path/to/sarif-schema-2.1.0.json` to validate the SARIF goldens against the pinned OASIS schema. The [M3 replay](docs/validation/M3.md#review-and-export-replay) includes the download command used by CI.

If Rust 1.95.0 is installed, run `cargo +1.95.0 test --workspace --locked` for changes that may affect minimum-version compatibility. The [CI workflow](.github/workflows/parser.yml) also builds and runs the CLI and probes from a scratch directory with an empty PATH. The [M1a report](docs/validation/M1a.md) has a local reproduction.

## Update a frontend source copy

Use the revision pinned in the [Pathologist inventory](docs/architecture/pathologist.md). Record the upstream file and selected routines, describe the local adaptation in [THIRD_PARTY.md](crates/slopjeger-core/THIRD_PARTY.md), and preserve the associated license. Keep an upstream checkout separate for optional comparison. The product build and normal tests use the local adaptation.

```sh
cargo tree --locked --target all -e normal,build,dev
cargo tree --locked -e features
cargo run --locked --example parser_probe
```

Keep Pathologist crates, the specialized IR and solver pipeline, and SQLite out of the product dependency tree. The [source-copy ADR](docs/adr/0001-pathologist.md) documents the boundary and the upstream comparison procedure.

## Prepare a review

Describe the work package or regression, the behavior visible to callers, and how a reviewer can reproduce it. Include the tests and platforms actually exercised. Use a minimized C++ fixture when reporting a bad finding, and include the command, expected result, actual JSON and any relevant configuration. Keep proposed rules and unverified CI evidence clearly identified in the validation docs.
