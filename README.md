# slopjeger

A source-only C++ linter in development for reviewing architecture changes, weakened tests, duplicated work and error-handling mistakes in human and agent patches.

The `default` profile runs five advisory syntax checks without Git, a runtime compiler or a compilation database. Five opt-in local checks use bounded preprocessing and overload lookup to review error conversions, failure paths, ignored results and marked stubs. Three opt-in project checks review component dependencies, duplicate function bodies and error conventions. Use `--diff` with the opt-in history and review checks to inspect project changes, weakened assertions and new inline suppressions. Use `--format sarif` to export a report for CI. Use `slopjeger rules` to browse checks by rule namespace.

Build or install the preview with Rust 1.95.0 or newer and a C/C++ build toolchain.

```sh
cargo install --path crates/slopjeger-cli --locked
slopjeger check .
slopjeger check src --only bug.branch-clone --format json
slopjeger check src --only errors.lossy-conversion --format json
slopjeger check . --only architecture.forbidden-dependency --format json
slopjeger conventions . --format json
slopjeger rules
slopjeger explain design.duplicate-body
```

Planned releases add reusable rule packs for recurring mistakes, configurable team policies and an opt-in security profile. [Shared rules and security roadmap](docs/plans/shared-rules-and-security.md)

Run the workspace checks from the repository root.

```sh
cargo test --workspace --locked
cargo fmt --all --check
cargo clippy --workspace --all-targets --all-features --locked -- -D warnings
```

[Documentation](docs/README.md) · [Project validation](docs/validation/M2.md) · [Roadmap](docs/plans/roadmap.md) · [Third-party source and licensing](crates/slopjeger-core/THIRD_PARTY.md)

[Calibration results](docs/validation/calibration.md) · [DeepSeek PR review setup](docs/review.md)

[Contributing](CONTRIBUTING.md) · [Agent guide](AGENTS.md)
