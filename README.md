# slopjeger

A source-only C++ linter in development for reviewing architecture changes, weakened tests, duplicated work and error-handling mistakes in human and agent patches.

**M0 prototype.** The Rust library parses C++ bytes, stores token origins and traverses literal include dependencies in memory. The CLI, preprocessor, semantic lookup and lint rules are still planned. No dependency on a Pathologist checkout is required.

Run the prototype tests with a Rust toolchain and a C/C++ build toolchain for the grammar.

```sh
cargo test --workspace --locked
cargo fmt --all --check
cargo clippy --workspace --all-targets --all-features --locked -- -D warnings
```

Start with the [documentation index](docs/README.md), [milestones](docs/plans/roadmap.md) or [comparison results](docs/validation/comparison.md). See [third-party source and licensing](crates/slopjeger-core/THIRD_PARTY.md).
