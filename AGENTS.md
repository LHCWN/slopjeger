# Working on SlopJeger

SlopJeger is a Rust workspace for source-only C++ linting. Start with the [roadmap](docs/plans/roadmap.md), the current milestone's acceptance table, and its linked validation report. The [contributor guide](CONTRIBUTING.md) has setup commands and a fixture workflow.

## Workspace map

- `crates/slopjeger-core/src/source.rs` and `source/` own snapshots, discovery, exclusions and original coordinates.
- `crates/slopjeger-core/src/frontend/` owns C++ parsing, preprocessing and source origins. `dependencies.rs` owns literal include lookup and traversal.
- `crates/slopjeger-core/src/engine.rs`, `config.rs`, `rules/` and `diagnostic.rs` own scan orchestration, policy, producers and reports.
- `crates/slopjeger-cli/` owns commands, argument validation and presentation. CLI fixtures and JSON goldens live under `tests/fixtures/` in that crate.
- `docs/plans/` defines delivery order. `docs/architecture/` records interfaces and constraints. `docs/validation/` records commands, outcomes and limitations.

## Implementation constraints

- Keep the product build compatible with Rust 1.95.0 and the locked dependencies. The analyzer runs on source snapshots with no compiler, build files, Git metadata or network access for a plain check.
- Read inputs through the supplied snapshot. Preserve exclusion and budget behavior and keep translation-unit state scoped to the entry and explicit configuration.
- Preserve half-open byte ranges in original source files. For macro output, retain spelling and invocation as separate evidence. Convert to display coordinates at the reporting boundary.
- Keep analysis demand-driven. For incomplete source or unsupported resolution, record the uncertainty and keep it out of definite claims. Test that unrelated valid source remains analyzable wherever the stage can isolate the error.
- Keep the frontend port focused on the routines a fixture needs. Preserve notices for adapted Pathologist code and update the [source inventory](crates/slopjeger-core/THIRD_PARTY.md). Check both dependency trees when changing a port or dependency.
- At the current development stage, prioritize clear code and contracts. When retiring an option, remove its implementation, report fields, dedicated tests and documentation together. Add compatibility support only when explicitly requested.
- Preserve stable rule IDs, exit codes and deterministic JSON. Update the [schema](docs/schemas/check-report-v1.schema.json), rule documentation and relevant fixtures when changing a supported contract.

## Commit messages

Describe the changes in the commit subject and body. Omit plan references, milestone names and IDs, phase numbers, and other planning details.

## Checks

Start with the affected integration test. Land the acceptance fixture with the implementation and exercise successful, legitimate negative and unsupported inputs. For source-origin regressions, assert the exact original bytes and file as well as the analysis outcome.

```sh
cargo test --workspace --locked
cargo fmt --all --check
cargo clippy --workspace --all-targets --all-features --locked -- -D warnings
python3 tools/validate-report-schema.py
git diff --check
```

The schema checker requires Python's `jsonschema` package. See the [test strategy](docs/validation/testing.md) for the rule case matrix and the [CI workflow](.github/workflows/parser.yml) for the Linux and Windows checks. Report which checks ran and identify any milestone gate that still needs evidence.
