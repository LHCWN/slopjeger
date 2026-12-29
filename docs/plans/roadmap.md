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

The table gives dependency order. Estimate effort after M0 identifies the cost of adapting copied code. Start corpus selection and CI early. Defer persistent caching, automatic fixes, a daemon and additional P1 checks until evidence justifies them.

## What to do next

1. Review the [M1a syntax preview](../validation/M1a.md) and confirm the hosted CI gate. Review the [M1b frontend progress](../validation/M1b.md) and continue with lookup and models in the [foundation plan](foundation.md). The [M0 semantic probe](../validation/M0.md) provides the overload fixture.
2. Prioritize a real policy walkthrough in [M2–M4](project.md). Follow a public API into a private component, show the source edge, add an allowed adapter and verify that the finding disappears. Then close a cycle by changing only a header and compare against the base.
3. Use the [experiments plan](experiments.md) to evaluate additional architecture and AI-slop checks without turning every idea into a release dependency. Run [regressions](../validation/regressions.md) and [comparisons](../validation/comparison.md) at each gate.
