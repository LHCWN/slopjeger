# SlopJeger documentation

[Repository](../README.md) · [Project analysis evidence](validation/M2.md) · [Git snapshot evidence](validation/M3.md) · [Roadmap](plans/roadmap.md)

Start with the [product scope](product.md). The [workflow guide](workflows.md#available-checks) covers the current CLI, including the built-in profiles and rule selection. The [foundation plan](plans/foundation.md) and [project plan](plans/project.md) define the 18 pilot checks.

## Using the linter

- [Install and verify a pilot archive](install.md)
- [Commands and deliverables](workflows.md)
- [Configuration and suppressions](configuration.md)
- [Reporting, coverage and exit codes](diagnostics.md) and [JSON schema](schemas/check-report-v1.schema.json)

## Building the engine

- [Engine stages and crate boundaries](architecture/engine.md)
- [Pathologist inventory](architecture/pathologist.md) and [source-copy decision](adr/0001-pathologist.md)
- [Parser and symbol facts](architecture/frontend.md)
- [Dependency graph](architecture/graph.md)
- [Rule interface and function models](architecture/rule-api.md)
- [Git comparison, baselines and caching](architecture/changes.md)

## Choosing checks

- [Syntax preview rules](rules/syntax-preview.md)
- [Rule categories and catalog](rules/catalog.md) and [graph checks](rules/graph-checks.md)
- [Error channels](rules/contracts.md) and [worked diagnostics](rules/error-checks.md)
- [Placeholder success](rules/placeholder-success.md)
- [Clone matching and false completeness](rules/clones.md)
- [Architecture proposals](rules/architecture.md) and [Code review proposals](rules/review-checks.md)
- [Experiments and prioritization](plans/experiments.md) and [longer-term research](plans/research.md)

## Planned rule workflows

- [M5 Shared rule packs](plans/shared-rules-and-security.md#m5--shared-rules) and [local rule authoring example](plans/rule-extension.md#add-a-local-rule-and-share-it)
- [Reusable matchers](plans/rule-extension.md#reusable-matcher-design) and [layered configuration](plans/rule-extension.md#configuration-and-rule-selection)
- [M6 Security profile and acceptance criteria](plans/shared-rules-and-security.md#m6--security-checks)

## Verifying results

- [M1b preprocessing, lookup, models and lossy conversion](validation/M1b.md)
- [M1c local foundation and validation](validation/M1c.md)
- [M2 project analysis and validation](validation/M2.md)
- [M3 Git snapshots, review and export](validation/M3.md)
- [M4 pilot coverage and performance](validation/M4.md)
- [Test requirements](validation/testing.md) and [future regression matrix](validation/regressions.md)
- [M0 calibration](validation/calibration.md) and [DeepSeek review setup](review.md)
- [Competitor comparison](validation/comparison.md)
- [Precision and performance](validation/benchmarks.md)
- [Pilot and agent workflow](validation/pilot.md)
- [References and open decisions](references.md)
