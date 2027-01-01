# M2 to M4 · Project analysis and pilot

[Documentation](../README.md)

## M2 — project analysis

[Implementation and validation evidence](../validation/M2.md)

| Package | Work and artifacts | Pass condition |
| --- | --- | --- |
| 2.1 Index | Freeze project declarations, resolve supported cross-file uses and construct typed edges under [dependency graph](../architecture/graph.md). | Reordering files does not change results. Same-name static functions remain distinct. Header declarations and definitions merge only with evidence. A type use, a function reference and a selected call retain distinct relation kinds and spans. Ambiguous edges cannot enforce policy. |
| 2.2 Architecture | Implement `architecture.forbidden-dependency`, configured projections and cycle witnesses. | A forbidden call and an allowed include between the same components are distinguished. Reverse direction and allowed adapters pass. Every step of a cycle links to a real compatible source edge. Exclusive branches cannot form a cycle. |
| 2.3 Structural comparison | Implement `design.duplicate-body` with verified groups and fixture-controlled hash collisions. | Three equivalent bodies yield one group. A changed external call, literal or binding relationship breaks equality. A forced collision never creates a clone. |
| 2.4 Conventions | Implement `errors.inconsistent-strategy` and read-only `conventions` using [error checks and convention drift](../rules/error-checks.md). Exclude the evaluated operation from its own peer set. | With default thresholds, 5 of 6 matching known peers among 10 eligible peers qualify. With 11 eligible peers coverage fails. A 3/3 split, adapters and duplicate declarations cannot manufacture dominance. Inference never blocks. |

**Exit evidence.** Save graph, clone and cohort golden reports, including an incomplete scope. Compare stage counts and peak memory with each feature disabled. Confirm that a syntax-only scan still passes M1a unchanged.

## M3 — changed-code and CI workflows

[Implementation and validation evidence](../validation/M3.md)

| Package | Work and artifacts | Pass condition |
| --- | --- | --- |
| 3.1 Git snapshots | Build temporary repositories with staged, unstaged, untracked, ignored, moved and deleted inputs. Resolve the requested revision exactly. | Compare each side with an independently materialized fixture scan under identical settings. No index or source mutation. Missing revision fails with exit 2. A deleted header cannot leak across snapshots. |
| 3.2 Matching and baseline | Implement [git history, baselines and caching](../architecture/changes.md) matching, explicit baseline writes, audit counts and compatibility checks. | Formatting and insertion preserve identity. A new duplicate consumes no old waiver. Changed header evidence can introduce a finding in an untouched caller. Ambiguous moves stay advisory. Malformed or incompatible baseline fails with exit 2. |
| 3.3 Project history | Add `errors.strategy-drift`, `architecture.new-component-cycle` and `design.duplicate-new-helper`. | Compare against uncontaminated base peers. Show a changed edge closing a cycle and an original helper predating a clone. Existing cycles, simultaneous new peers and ambiguous identities do not yield unsupported historical claims. |
| 3.4 Review and export | Add `tests.assertion-regression`, `review.new-suppression` and SARIF. | Replacing an assertion with literal true is reviewed. Moving it unchanged is clean. Adding a waiver appears in the audit even when it hides a finding. Validate SARIF schema, locations, fingerprints and exit parity with JSON. |

**Exit evidence.** Publish a replayable Git fixture sequence with expected introduced, unchanged, resolved, uncertain and suppressed counts per step. Include a policy-only change, a missing base object and a changed overload. Full two-snapshot analysis remains the correctness reference for every optimization.

## M4 — validation and pilot release

[Implementation and validation evidence](../validation/M4.md)

| Package | Work and artifacts | Pass condition |
| --- | --- | --- |
| 4.1 Quality | Freeze rule versions and defaults, evaluate the 18 planned checks on held-out inputs and document decisions per rule. | Each check has a disposition, evidence count, coverage, limitations and owner. Promote only under [precision and performance](../validation/benchmarks.md). Sparse rules may ship advisory. Disable persistently misleading checks and record the scope change. |
| 4.2 Performance | Run [precision and performance](../validation/benchmarks.md) on the frozen release candidate. Record a cold two-snapshot baseline. | Publish all measurements and any missed targets. Require a documented disposition for each miss. A cache, if added, must match uncached findings and coverage on the entire invalidation suite. |
| 4.3 Packaging | Produce locked Linux and Windows builds, checksums, notices, example configuration, CLI reference, schemas, rule pages, agent instructions and rollback notes. | On clean hosts run the M1a demo, semantic fixture and a prepared M3 repository offline. Verify archives, version output and dependency audit. All mandatory [test strategy and acceptance](../validation/testing.md) jobs pass on both platforms. |
| 4.4 Pilot | Prepare advisory rollout with an identified maintainer, pinned configuration and review log. | Demonstrate installation, review, suppression audit, baseline regeneration and rollback. Publish the pilot protocol in [agent workflow and pilot](../validation/pilot.md). Treat enforcement as a separate decision after pilot review. |

**Release decision.** Block shipment on incorrect source attribution, cross-snapshot contamination, silent incomplete comparison, unsafe default promotion, nondeterminism or a failed mandatory integration test. Record version, platform, corpus manifest, results and outstanding advisory limitations together. A reduced preview must identify which milestones remain open.

Use the pilot review log to collect recurring mistakes and potential security rules with authorized examples. The [M5 and M6 delivery plan](shared-rules-and-security.md) covers shared rule authoring, reuse and a dedicated security pilot after this release.
