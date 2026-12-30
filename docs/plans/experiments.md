# Selecting the next rules

[Documentation](../README.md) · [Architecture candidates](../rules/architecture.md) · [Code review candidates](../rules/review-checks.md)

The 24 candidates are experiments. Keep the 18 pilot checks as the reference build. Prioritize problems with a reproducible witness, a clear owner and a plausible repair. Avoid raw complexity scores and warnings based only on missing references.

Use the same fixture and field review criteria for reusable checks proposed by developers or agents. Shared rule delivery and the security profile have their own acceptance tables. [M5 and M6 plan](shared-rules-and-security.md)

| Experiment | Earliest dependency | Deliverable and decision |
| --- | --- | --- |
| E1 · Lost work | M1b models and bindings | Prototype discarded transforms and overwritten results. Compare with ignored-result and failure-as-success. Merge into an existing rule if only the explanation changes. |
| E2 · Module boundaries | M2 include projection | Try private-header imports and production-to-test dependencies on two configured component layouts. Compare with the generic forbidden edge. Prefer policy presets if no new evidence is needed. |
| E3 · Public API drift | M2 type identities and aliases | Trace one private type through an exported alias. Require exact signature and declaration spans, then test an opaque handle and a dependent alias. |
| E4 · Review regressions | M3 matching | Replay expected-from-actual, disabled tests and dropped options. Match moved tests and changed overloads. Reject evidence derived solely from removed lines. |
| E5 · Indirect boundaries | M3 graph comparison | Test a forbidden transitive path alongside a valid gateway path. Stress a high-degree graph. Cap search work and report truncation. |

## Decision record for each prototype

1. Write the positive, closest legitimate negative and ambiguous fixture first. Define expected primary and related sites, abstention and reason. Complete the [rule minimum](../validation/testing.md) before field evaluation.
2. Replay the same cases against the pilot build and [comparators](../validation/comparison.md). Record unique actionable findings, duplicates, reviewer disagreements, coverage change, peak memory and latency.
3. Retain as experimental only with a demonstrated distinct issue or clearer actionable evidence. Merge overlapping checks. Defer if the required semantic evidence is unavailable. Record discarded hypotheses to avoid reintroducing noisy patterns.
4. Freeze the version and evaluate on untouched projects. Apply the [promotion gates](../validation/benchmarks.md) separately for each rule. Passing examples alone never enables blocking.

**First choice.** Try private-header imports and expected-from-actual. The first uses the working include graph and explicit ownership. The second tests whether history and local bindings expose a regression beyond a literal true assertion. Defer policy forks and orchestration until owners can specify their valid exceptions.
