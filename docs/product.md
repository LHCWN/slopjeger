# Product scope and limits

[Documentation](README.md)

AI agents can produce code that compiles and passes tests while making its long-term maintenance harder: a second implementation of an existing operation, a wrapper with no additional responsibility, loss of error information, an unfinished implementation presented as successful, or a test weakened to accept the new behavior. These patterns can also occur in human-written code. The tool must find observable problems, not infer authorship.

Build a **deterministic, compiler-independent quality gate for agent-assisted C++ changes**, complementary to the compiler, clang-tidy, Cppcheck and tests. Run it directly on sources during the edit/review cycle, without a successful build, compiler headers, compile commands, external LLM calls or mandatory project setup.

Six areas guide rule selection.

| Area | User value |
| --- | --- |
| C++ correctness and simplification | Fast feedback on a deliberately limited subset of established checks |
| Unnecessary complexity | Detect added clones, trivial adapters, redundant guards and suspiciously unused inputs |
| False completeness | Expose placeholders that return success, swallowed failures and trivial or weakened tests |
| Architecture | Show a changed dependency path, boundary violation or exposed implementation type with its source witnesses |
| Convention drift | Identify additions that diverge from an established component's contracts and conventions |
| Security | Catch supported C++ security mistakes with concrete evidence, scoped coverage and reviewed policy |

Developers and agents should be able to capture recurring mistakes as small, testable rules. Teams can keep domain-specific checks in a shared versioned catalog, and generally applicable checks can be contributed upstream. The [shared rules and security plan](plans/shared-rules-and-security.md) describes both workstreams after the first pilot.

The most promising differentiator is the combination of **C++-specific semantic analysis, evidence-backed diagnostics, dependency-graph checks and new-debt detection in the context of a component**. A generic syntax matcher alone is insufficient; a full replacement for Clang is not needed. Our existing Rust/Tree-sitter infrastructure in [Pathologist (trace)](https://github.com/LHCWN/pathologist) substantially changes the implementation strategy: reuse its established frontend, preprocessing and symbol-resolution techniques rather than starting a second C++ analyzer from scratch. The linter should remain a separate, lightweight product.

## What is *not* the product

- AI authorship detection, a universal code quality score, an LLM reviewer, a formatter or an automated wholesale refactoring tool.
- A compiler-equivalent frontend, complete overload/alias resolution, full call-graph construction, or a high-assurance sound analyzer. Supported direct-call and dependency edges, existing preprocessing and practical symbol/type resolution are deliberately in scope.
- A new specialized IR, Pointer Assignment Graph (PAG), Andersen/other general-purpose pointer analysis, general-purpose interprocedural constraint solver, full effect language, or whole-program alias/lifetime analysis. These are explicitly out of scope, not deferred mandatory milestones. Do not run the existing heavy Pathologist pipeline as a fallback. Narrow per-rule facts, ordinary local control-flow graphs and simple dependency-graph algorithms are sufficient.
- Exact parity with clang-tidy rules. Syntax-only implementations often have different applicability.
- Enforcing modern C++ idioms indiscriminately in a legacy codebase. Follow the configured standard and the project's local conventions.
- Proving all functions are used, all failures propagate, all tests are sufficient, or all abstractions are justified.
- A universal language-neutral IR, LSP, IDE extension, daemon or commercial build integration in the first release.

Useful missing detection is preferable to noisy false positives. Incomplete analysis must still be visible in coverage reporting.
