# Precision and performance

[Documentation](../README.md)

## Corpus and precision gates

Create a manifest of pinned repositories/commits, licenses, exclusion rules, component groupings and scan settings. Candidate projects: fmt, spdlog, nlohmann/json, GoogleTest, Catch2, selected LLVM subsystems and a library with typed error/status contracts. Include at least one deliberately mixed error-strategy project as a negative control, not just code suitable for positive demos. Include supported compiler configurations when doing clang-tidy comparison. Use only authorized or public sources; keep any corporate code/evaluation records inside authorized environments.

For each rule, sample findings by rule and project. Reviewers label whether observation is correct, actionable bug/debt, legitimate advisory, wrong, or uncertain. A valid advisory is not a definite defect. Record severity, common false-positive causes, coverage and sampling counts. Use a dev set for refinement, held-out projects/commits for evaluation; no tuning against the hold-out. Review a subset independently with two reviewers when practical.

For default blocking promotion, require at least 30 independently reviewed held-out findings per rule across at least two projects and at least 90% actionable precision. Divide confirmed actionable findings by all sampled findings, including uncertain labels. Publish counts and a 95% Wilson interval. At 30 findings, 27 actionable passes the numerical threshold and 26 fails. Keep fixture detection rates separate from field precision. Sparse rules: inspect all available examples and stay nonblocking until sufficient evidence. A systematic false-positive class blocks promotion even if aggregate precision is high. Inferred conventions remain nonblocking regardless of observed precision. Do not equate number of warnings with code quality or false positive rate.

For overlaps with existing tools, compare on well-defined patterns and record categories: equivalent finding, SlopJeger-only, comparator-only, unsupported/unknown. Compiler-backed tool output is not ground truth; review discrepancies. Prefer default rules where the tool adds value in actual agent workflows. Record relative runtime assumptions.

## Performance targets — explicitly provisional

Benchmark a declared reference machine, e.g. contemporary 8-core Linux SSD, 16 GB RAM; also test Windows. Use Rust release build, fixed corpus and configuration, recorded thread count, process start state, cache conditions, time median/p95 and peak RSS. Include small-file and template/large-header stress tests, clone-heavy inputs, code with many preprocessors. Record total scan, preprocessing, raw/semantic parsing, lookup, graph/index, models/local rules and Git comparison separately; compare reused frontend enabled vs syntax-only rule selection and graph memory overhead. Measure header-context repetition and cache/invalidation correctness.

| Scenario | Initial engineering objective |
| --- | --- |
| 10k eligible non-generated LOC, local scan | <= 0.5 s median |
| 100k LOC, cold default scan | <= 3 s median |
| 1M LOC, cold project scan | <= 30 s median; <= 1.5 GiB peak RSS |
| Warm diff of a few small files in 1M LOC, once summary/cache and dependency invalidation exist | <= 1–2 s median, no stale findings |
| 2x similarly shaped corpus | No uncontrolled quadratic time/memory growth; investigate scaling |

Use at least 20 measured repetitions per scenario, report nearest-rank p95 and median, and distinguish an empty application cache from a cold OS page cache. Compare coverage totals and output digests before interpreting speedups. Mark warm-cache runs inapplicable until caching exists. Targets are not measured. M0/M1 must estimate actual grammar throughput and recalibrate with owner approval. Compare equivalent coverage and rule sets, not fast partial scan to a slow complete scan. First cold diff may scan both snapshots. Prefer measured optimization over generalized incremental architecture. Alert on persistent regression on a controlled runner; avoid blocking on noisy single CI timing.
