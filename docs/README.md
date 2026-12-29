# slopjeger documentation

[Repository](../README.md) · [Current evidence](validation/M2.md) · [Roadmap](plans/roadmap.md)

Start with the [product scope](product.md). The [foundation plan](plans/foundation.md) and [project plan](plans/project.md) define the 18 pilot checks. The larger catalogs contain proposals. Only the evidence reports describe delivered functionality.

## Using the linter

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
- [C++ and structural catalog](rules/catalog.md) and [graph checks](rules/graph-checks.md)
- [Error channels](rules/contracts.md) and [worked diagnostics](rules/error-checks.md)
- [Placeholder success](rules/placeholder-success.md)
- [Clone matching and false completeness](rules/clones.md)
- [Architecture proposals](rules/architecture.md) and [AI-slop proposals](rules/ai-slop.md)
- [Experiments and prioritization](plans/experiments.md) and [longer-term research](plans/research.md)

## Verifying results

- [M1b preprocessing, lookup, models and lossy conversion](validation/M1b.md)
- [M1c local foundation and validation](validation/M1c.md)
- [M2 project analysis and validation](validation/M2.md)
- [Test requirements](validation/testing.md) and [future regression matrix](validation/regressions.md)
- [M0 calibration](validation/calibration.md) and [DeepSeek review setup](review.md)
- [Competitor comparison](validation/comparison.md)
- [Precision and performance](validation/benchmarks.md)
- [Pilot and agent workflow](validation/pilot.md)
- [References and open decisions](references.md)
