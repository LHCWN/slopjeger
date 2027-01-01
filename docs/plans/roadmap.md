# Delivery roadmap

[Documentation](../README.md)

Build in small reviewable increments. Each row in the detailed milestone tables is a work package with a testable exit condition. Land its fixtures with the implementation. Each milestone closes with a clean-checkout reproduction command, expected output, actual CI run, measured limitations and a link to the evidence in `docs/validation/M*.md`. Record deferred items and their effect on the release. An ADR alone cannot close a runtime gate.

| Milestone | Requires | Demonstrable outcome |
| --- | --- | --- |
| M0 | Existing source and fixtures | Reproducible frontend experiment and documented source copies |
| M1a | M0 raw parser gate | First installable source-only CLI |
| M1b | M1a and M0 semantic gate | One complete overload-aware error diagnostic |
| M1c | M1b | All ten P0 rules available for evaluation |
| M2 | M1b for indexing, M1c for exit | Project analysis with source witnesses |
| M3 | M1a for snapshot work, M2 for exit | Git review, debt baseline and CI export |
| M4 | M1a for corpus collection, M3 for exit | Reproducible pilot release |
| M5 | M3 comparison and policy audit, M4 reference release | Projects can author, share, pin, configure and selectively disable reusable rules offline |
| M6 | M5 rule provenance, pinned policy and advisory rollout | An opt-in C++ security profile with source-backed findings, measured coverage and per-rule enforcement decisions |

The implemented `default` profile selects five advisory syntax checks. Rule namespaces classify findings by purpose. The 18 planned M4 checks remain the reference for the pilot. Collect recurring mistakes and security cases during M4, then use them to test M5 matchers and rule authoring. Prototype security checks against the available C++ facts during M5. Deliver the security profile after M5 supplies pinned packs, scoped config and policy audit. Defer persistent caching, automatic fixes, a daemon and additional P1 checks until evidence justifies them.

## What to do next

1. The maintainer confirmed hosted CI for the [ten-rule local foundation](../validation/M1c.md).
2. The hosted Windows and Rust 1.95.0 jobs passed for the published M2 project checks and M3 snapshot and comparison work. [M2 evidence](../validation/M2.md) · [M3 evidence](../validation/M3.md)
3. The hosted matrix passed for project history, review and SARIF. M4 has initial holdout scans, a controlled two-snapshot benchmark and configured revision pairs from LLVM and OpenHarmony. Recovery indexed every eligible file in the full Ability Runtime and HDF Core replays. Semantic coverage remains partial for nearly all files and supported history checks still need evidence. [M3 hosted evidence](../validation/M3.md#platform-evidence) · [OpenHarmony examples](../validation/M4.md#openharmony-example-projects)
4. Use the [experiments plan](experiments.md) to evaluate additional architecture and code review checks without turning every idea into a release dependency. Run [regressions](../validation/regressions.md) and [comparisons](../validation/comparison.md) at each gate.
5. During the M4 pilot, collect recurrence examples with an owner and expected evidence. In M5, prove reuse with two independent rules over one matcher. Deliver typed TOML authoring, pack validation and pinning, named profiles, scoped overrides and rule or pack disablement. Evaluate a bounded DSL and Python pack authoring on reviewed cases. [M5 Shared rules](shared-rules-and-security.md#m5--shared-rules)
6. Pilot an opt-in security profile with a decision for each rule. Start with fixed-array bounds and discarded required validation results. Include sensitive data sent to logs when the necessary source, destination and redaction evidence is supported. [M6 Security checks](shared-rules-and-security.md#m6--security-checks)
