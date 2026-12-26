# Research and expansion

[Documentation](../README.md)

Research question: are certain structural and convention-debt patterns more prevalent in agent patches for comparable tasks, and does deterministic feedback reduce them without harming correctness?

Use pinned real issues and base commits; obtain human reference patches and multiple independent agent solutions with documented model/tool/prompt/time budgets. Do not assume human patches are ideal. Blind reviewers where possible; matched comparisons across task/repo and patch size. Randomized or counterbalanced feedback/no-feedback conditions; compare to clang-tidy/C++ competitors and a generic syntax linter where relevant. Measure test/behavior correctness, independent reviewed maintainability, changes/churn, convention drift, review iterations, latency and tokens. Publish dataset construction, rule versions, calibration, coverage and uncertainty. Avoid labeling code authorship as detected by the lint rules.

For additional languages, reuse only proven common infrastructure (source discovery, rule execution, graph-query utilities where appropriate, diagnostic/report, baseline, diff, cache, evaluation). Keep language-specific frontend facts, graph evidence, API models and policies; Rust Result, Java exceptions, Go tuples and C++ failure channels have different semantics. Implement a second-language prototype after C++ validation; no language-neutral specialized IR.

Potential next convention families (backlog, not default checks):

| Candidate policy | Evidence of drift | Valid counterexample / analysis limit |
| --- | --- | --- |
| Logging API | New direct printf/std::cerr call in a component with explicit required logging façade | CLI output, tests, low-level diagnostics; do not infer all output is logging |
| Ownership idiom | New known raw owning allocation in a component with a documented RAII wrapper | Non-owning raw pointer/ABI or custom allocator; lifetime/ownership must not be guessed from spelling |
| Locking API | An explicit manual lock/unlock pair introduced where a specific modeled RAII lock contract is required | Custom protocols, deliberate unlock/relock; no claim of correct synchronization without stronger analysis |
| Additional boundary conventions | Extend the initial explicit adapter-bypass rule to new modeled APIs or components | Tests and adapter implementations; respect dependency direction and unknown call resolution |
| Project-specific helpers | A new exact structural clone of a previously established helper that was available in the base scope | Deliberately separate types/contracts/visibility; do not claim substitutability |

Each family requires observable contract, scope, valid boundaries, uncertainty model and demonstrated corpus value. Reuse the policy/evidence mechanism, not a universal “project style” score. A Clang-backed verifier or import of clang-tidy diagnostics may improve semantically difficult rules later; never require it for default source-only workflow.
