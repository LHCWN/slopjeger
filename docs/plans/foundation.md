# M0 and M1 · Frontend and local checks

[Documentation](../README.md)

## M0 — verify reuse and bound risk

| Package | Work and artifacts | Pass condition |
| --- | --- | --- |
| 0.1 Inventory | Pin the revision in [pathologist source inventory](../architecture/pathologist.md), record manifests, license and attribution, trace parser, preprocessing, lookup, graph and function models to source. Record dependency and feature evidence in [ADR 0001](../adr/0001-pathologist.md). | Each capability has a named entry point or documented coupling, smallest required source subset, test and fallback. Audit the product dependency graph separately from the reference experiment. |
| 0.2 Raw parser | Build a standalone Rust probe and compare with the reference on templates, aliases, catch blocks, test macros, conditional declarations, headers and incomplete source. Record Linux and Windows build smoke results. | Every input has an expected original span or documented abstention. A malformed function leaves a valid sibling analyzable. Raw probe runs with no compiler, Git or compilation database at runtime. This unlocks M1a. |
| 0.2a Include graph | Exercise the local Pathologist adaptation on an in-memory snapshot. | Verify exact include spans, ordered roots, forward and reverse traversal through a cycle, duplicate sites, unresolved targets and isolated snapshots with `cargo test --locked -p slopjeger-core --test dependencies`. |
| 0.3 Semantic probe | Trace one header declaration through preprocessing, macro invocation, two overloads with different contracts, a selected model and both include and direct-call witnesses. Test a missing header and an ambiguous call. | Exact editable bytes and correct selected signature on the supported case. Neither control yields a definite model match. A base-only header test proves reads are isolated. Product prototype excludes prohibited dependencies. This unlocks M1b. |
| 0.4 Calibration | Pin development and hold-out corpora, reference machine, test framework and initial project policy. Compare representative patterns with sloplint, Cppcheck and clang-tidy where runnable. Capture raw and semantic probe timings separately. | Publish inputs, versions, coverage and comparison gaps. Confirm the platform matrix and source budgets. Verify copied files against the source inventory and license. |

**Decision if 0.3 fails.** Continue M1a using the raw adapter. Identify the smallest failing fixture and isolate the coupled helper. Copy only the affected routine and retest its local adaptation. If still blocked, publish the syntax preview with explicit limitations and leave M1b and the full pilot open. Never silently substitute name matching for resolution.

## M1a — first source-only CLI

[Implementation and validation evidence](../validation/M1a.md)

| Package | Work and artifacts | Pass condition |
| --- | --- | --- |
| 1a.1 Foundation | Add the CLI crate and update the lockfile, MSRV, CI and a fixture runner. Implement in-memory and filesystem snapshots, root selection, exclusions, budgets and source coordinates. | The same bytes from either provider produce identical spans. Exercise spaces, Unicode, CRLF, symlinks, invalid bytes, empty trees, ignored files and oversized inputs. Counts balance under [diagnostics and enforcement](../diagnostics.md). |
| 1a.2 Vertical slice | Register only `bug.branch-clone`. Implement `check`, `rules`, `explain`, text/JSON, rule selection, policy and suppression handling. | A bare directory with identical branches yields one observation with both sites. Changing a literal removes it. A side-effecting condition gets no removal fix. Preprocessing, project indexing and Git counters are zero. |
| 1a.3 Syntax preview | Add `bug.empty-catch`, `bug.chained-comparison`, `simplify.redundant-return` and `tests.trivial-assertion`. Publish the JSON schema, rule pages and example transcripts. | Five registered checks pass [test strategy and acceptance](../validation/testing.md). One and multiple workers emit byte-identical JSON. Test exit 1 using a synthetic eligible rule in the harness. Experimental checks remain advisory. |

**Demo.** Run `slopjeger check . --only bug.branch-clone --format json` in an unpacked fixture with no Git metadata or build files. Verify exact JSON against a golden file, then rerun with a valid suppression and with an invalid rule ID. Expect exits 0, 0 and 2 for the advisory preview.

## M1b — prove the flagship path

[Frontend, lookup and model validation progress](../validation/M1b.md)

| Package | Work and artifacts | Pass condition |
| --- | --- | --- |
| 1b.1 Context and origins | Integrate the local frontend, ordered include search, explicit defines, source maps and budget counters. | Two translation units include the same header under opposite defines. Definitions stay separate. Repeated equivalent observations collapse. Truncated expansion yields a coverage reason and no definite claim. |
| 1b.2 Lookup and models | Resolve supported scopes, signatures and overload sets. Implement the minimum [models and rule api](../architecture/rule-api.md) registry for expected, optional and configured status. | Same spelling with mismatched namespace, receiver or parameter type cannot select a model. Conflicting models fail validation. Mixed candidates remain unknown. |
| 1b.3 End-to-end rule | Implement `errors.lossy-conversion` from [error checks and convention drift](../rules/error-checks.md) using binding, guard, call and return observations. | The positive fixture shows the original return span, selected declaration, guard and contract. An absence-only overload, intervening unknown write, nested lambda and unrelated parse error have independent expected results. Repeat through a mapped macro. |

**Exit demonstration.** Change only the selected declaration from an expected result to an optional result. The diagnostic disappears for the supported absence case. Removing the declaration instead produces uncertainty. This distinction must survive JSON serialization.

## M1c — complete the local foundation

| Package | Work and artifacts | Pass condition |
| --- | --- | --- |
| 1c.1 Failure paths | Add `errors.failure-as-success` and `errors.mixed-domain-channels`. Introduce a small local CFG only if the fixtures require it. | Distinguish modeled success from unknown status, recovery from logging, local catch from escaping throw and nested functions from their enclosing scope. A single failure path yields one primary issue. |
| 1c.2 Results and stubs | Add `errors.ignored-result` and `errors.placeholder-success`. Document contract and marker requirements. | Discarded modeled result and explicit stub returning success produce evidence. Intentional discard, mock, unrecognized integer status and marker without success are controls. |
| 1c.3 Stabilization | Exercise all ten P0 checks with common fixtures and budgets. Capture first cold scan timings and per-stage memory. | At least 130 rule-case assertions under [test strategy and acceptance](../validation/testing.md). No enabled rule lacks documentation or a registered producer. Excluding semantic rules eliminates semantic work. Re-audit dependencies. |
