# Pathologist source inventory

[Documentation](../README.md)

Use the Tree-sitter grammar directly. Keep copied Pathologist routines in the core modules that use them. SlopJeger owns rule execution, focused facts, policy, change comparison and diagnostics.

## Reuse inventory and integration boundary

Static inspection of the local [Pathologist revision 306f0cb](https://github.com/LHCWN/pathologist/tree/306f0cb4e991e49a17d4a0d3f30e7cff5dfb7325) establishes the following constraints. These are source observations. Full frontend parity, adaptation effort and throughput remain unverified.

| Evidence at this revision | Design consequence |
| --- | --- |
| `Cargo.lock` resolves `tree-sitter` 0.25.10 and `tree-sitter-cpp` 0.23.4. `crates/trace-cxx/src/parse.rs` configures thread-local parsers and imports `trace_preproc::LineMap`. | Start the raw path with this locked pair directly. Run identical inputs through the reference adapter in an isolated experiment to identify normalization needed for parity. |
| Both `crates/trace-preproc/Cargo.toml` and `crates/trace-cxx/Cargo.toml` require `trace-ir` unconditionally. The latter also requires the former. | Neither crate can be linked unchanged under the product dependency constraint. A wrapper alone cannot remove the dependency. Keep any reference build outside the product workspace. |
| `trace-preproc/src/{options,preprocessor}.rs` under `crates/` uses test partitions, cached file probes, canonical paths and filesystem reads. `line_map.rs` stores byte mappings and macro provenance. | Isolate path operations and all reads behind a snapshot interface. Test whether both endpoints of each editable span can be recovered. A line match alone is insufficient. |
| `trace-cxx/src/deps.rs` defines a path-based `IncludeGraph` with `trace_ir::TestPartition`. Overload handling appears in `lower.rs` and `merge.rs`. | Audit the lookup call chain before budgeting reuse. Include edges can seed dependency analysis. A direct call still needs independent resolution evidence. |

**Local source copies.** See the [source inventory](../../crates/slopjeger-core/THIRD_PARTY.md) and [preserved MIT license](../../crates/slopjeger-core/LICENSE-Pathologist). Copies cover C++ parser setup, reset, token mapping, include traversal and parts of the preprocessing lexer and conditional tracking. The bounded preprocessing tests exercise exact spelling and invocation ranges. [M1b frontend evidence](../validation/M1b.md)

For each subsequent copy, identify the smallest functions and supporting types needed by a failing test. Copy from the pinned commit, check file-specific notices, record local changes and compare the result against expected upstream behavior. Replace dependencies on IR types with narrow local data only where the behavior is understood. Leave unsupported cases unknown. Review updates manually and keep production builds and tests independent of upstream. The table below scopes future copies.

| Existing capability or idea | Linter decision |
| --- | --- |
| Source discovery, include roots, custom preprocessing, macro/source mappings | Reuse the suitable parts of `trace-preproc` and frontend utilities. Preserve the original source origin and record inferred/unknown macro state. |
| Actual Tree-sitter parser configuration, grammar adaptation, parser recovery and C++ normalization | Reuse existing parser logic and regression fixtures. Do not develop an independent C++ grammar or generic parser. |
| Namespaces, scopes, declarations, C++ type recovery, overload ranking, member lookup | Copy the supported lookup routines and indexes; provide candidate sets and uncertainty. Validate concrete cases without importing specialized lowered instructions. |
| Dependency graph / include and symbol relations | Reuse existing graph construction or applicable algorithms; audit actual API and representation. Use a small typed edge graph, extending only for required rule kinds ([dependency graph](graph.md)). |
| Function Models and established API-specific knowledge | Reuse useful signatures, matching logic, modeling patterns and tested knowledge. Adapt to a small descriptive linter model registry ([models and rule api](rule-api.md)), not to the solver's generic effect execution. |
| Pathologist's specialized `Program`/IR lowering, PAG/Andersen solver and export pipeline | Excluded. Do not require `trace-analysis`, `trace-pipeline`, `trace-db`, pointer constraints, or SQLite for linting. Sharing independent source-location/ID/type helpers is fine if separable from the specialized IR. |
| Pathologist regression corpus and performance experience | Reuse compatible licensed fixtures for supported frontend cases, especially macros, overloads, member lookup, aliases and headers; add linter-specific tests. |

M0 records the dependency diagram and the disposition of each candidate in the source inventory. Skip unused helpers and entire subsystems. Check the locked dependency tree for any Pathologist crate, solver, pipeline or SQLite dependency. Include the original license in release archives.

See [ADR 0001](../adr/0001-pathologist.md) for the function-level audit, copy decisions and tests. Use the [M0 evidence report](../validation/M0.md) to distinguish working code from proposed ports.
