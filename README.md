# slopjeger

A source-only C++ linter in development for reviewing architecture changes, weakened tests, duplicated work and error-handling mistakes in human and agent patches.

The default scan runs five advisory syntax checks without Git, a runtime compiler or a compilation database. The opt-in `errors.lossy-conversion` check uses bounded preprocessing and overload lookup to trace typed errors converted into absence or a configured failure status.

Build or install the preview with Rust 1.90 or newer and a C/C++ build toolchain.

```sh
cargo install --path crates/slopjeger-cli --locked
slopjeger check .
slopjeger check src --only bug.branch-clone --format json
slopjeger check src --only errors.lossy-conversion --format json
slopjeger rules
slopjeger explain bug.branch-clone
```

Run the workspace checks from the repository root.

```sh
cargo test --workspace --locked
cargo fmt --all --check
cargo clippy --workspace --all-targets --all-features --locked -- -D warnings
```

[Documentation](docs/README.md) · [Lookup and rule evidence](docs/validation/M1b.md) · [Roadmap](docs/plans/roadmap.md) · [Third-party source and licensing](crates/slopjeger-core/THIRD_PARTY.md)

[Calibration results](docs/validation/calibration.md) · [DeepSeek PR review setup](docs/review.md)

[Contributing](CONTRIBUTING.md) · [Agent guide](AGENTS.md)
