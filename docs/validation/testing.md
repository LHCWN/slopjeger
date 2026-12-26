# Test strategy and acceptance

[Documentation](../README.md)

## Rule-level test strategy

For each shipped rule, test at least five positive and five legitimate negative cases plus three unknown/unsupported cases (more for complex rules). Test exact rule ID, location, evidence, confidence/block eligibility, reason for applicable abstention and absence of misleading diagnostics. A negative test should compile where practical; validate selected fixtures using appropriate C++ standard/compiler in a development CI job, not at analyzer runtime.

Essential edge-case matrix:
- C++11/14/17/20/23 source forms; unknown standard; templates/concepts, dependent names, overloaded operators, lexical shadowing, lambdas, namespace/class scopes, header declarations/definitions and multiple includes.
- Reused frontend regression fixtures: object/function-like macros, macro-generated calls and spelling/invocation source maps, include roots/shadowed headers, guards, conditional mutually exclusive definitions, missing includes, inferred vs explicit defines, malformed code and multiline directives. Test context separation and deduplication. Verify source-only mode without compiler configuration.
- RAII destructor effects, volatile, side effects, alias/address escape, explicit reinit, unknown member calls, short-circuit, control exits. Supported cases only.
- Error-channel combinations in [error checks and convention drift](../rules/error-checks.md); optional absence vs failure, expected<optional<T>, E>, expected<T, error_code>, zero vs nonzero status, custom status/Result and explicit “unknown”. Local caught throw, nested lambda, valid throwing overload and intentional C ABI translation.
- Explicit and inferred component policies, small/bimodal/low-coverage cohorts, repeated declarations, adapter exclusions, new outlier vs deliberate migration.
- Overload/model resolution: same-name overloads with different result contracts, namespace/receiver/const/ref differences, aliases/default arguments, wrong-signature model, unknown and mixed candidate contracts, unsupported indirect calls. Test unrecognized model types and explicit overrides; never guess a status from a name.
- Dependency graph: include vs symbol vs direct-call edge separation, edge source spans, declaration/definition deduplication, static same-name symbols, ambiguous overloads, allowed and forbidden cross-component edges, real new SCC/cycle witness, allowed cycles, mutually exclusive configurations, test-only observations vs legitimate callbacks/public entry points, missing/unknown edges. No false assertion of dead code or absolute reachability.
- Demand-driven engine: syntax-only rule selection performs no unused preprocessing/semantic/dependency stage, model-only/local checks use only their prerequisites, cache invalidation handles a changed header/define/overload peer.
- GoogleTest/Catch2 test macros, valid no-crash tests, helper assertions, async fixture and intentional mocks.
- Unicode file/identifier/comments, CRLF, BOM, invalid bytes, path spaces, symlinks, generated/vendor and very large/malformed files. Bounds on time, size and memory; explicit skip reporting.

Fuzz/property test parser adapter and normalization: no panics, no invalid ranges, deterministic findings and correct local-binding normalization. Cache-on/off equivalence tested if caching implemented.

## Integration acceptance

- `cargo fmt --all --check`, `cargo clippy --workspace --all-targets --all-features -- -D warnings`, `cargo test --workspace --locked` (document necessary exceptions).
- CLI works in clean temporary directories and repositories; verifies exit codes, valid/invalid config, explicit suppressions, profiles, filters and empty project.
- JSON/SARIF schemas validate; correct source offsets for CRLF and multibyte code; deterministic ordering by path/range/rule ID across repeated runs and worker counts.
- No writes to source in check mode; no source/network exfiltration, implicit compiler, build, repo hooks, dynamic code execution or LLM calls. Git is only necessary for Git-dependent modes. Run binaries in a clean environment without compiler, build files or compile_commands.json.
- Verify the source inventory and preserved notices. Build a standalone checkout with no adjacent Pathologist source. Audit Cargo dependencies and features for all targets and require zero Pathologist crates. Require no mandatory specialized Pathologist Program/IR, PAG, Andersen, general-purpose flow solver, pipeline or SQLite dependency. No execution path silently invoking full Pathologist analysis. Test reused frontend compatibility against pinned revision, including preprocessor/lookup regressions.
- Explicit failure for missing requested Git base, invalid configuration/model, unreadable input or incomplete mandatory operation. Coverage includes files/bytes, skipped ranges/candidates and reasons; skipped input does not silently become a clean certainty.
- Diff/baseline/fingerprint regressions: insertion, formatting, rename, repeated identical findings, changed rule/evidence/version, out-of-range/malformed baseline, changed peer, real new defect, stale cache and base config change.
