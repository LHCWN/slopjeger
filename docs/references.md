# References and open decisions

[Documentation](README.md)

Primary references:
- Existing Pathologist / trace: https://github.com/LHCWN/pathologist
- System architecture and crate boundaries: https://github.com/LHCWN/pathologist/blob/306f0cb4e991e49a17d4a0d3f30e7cff5dfb7325/docs/SYSTEM_ARCHITECTURE.md
- C++ frontend behavior, overload/value-category and source-model limitations (reference for extraction only, not a requirement to use IR): https://github.com/LHCWN/pathologist/blob/306f0cb4e991e49a17d4a0d3f30e7cff5dfb7325/docs/IR.md
- Options, bare-tree preprocessing and optional configuration: https://github.com/LHCWN/pathologist/blob/306f0cb4e991e49a17d4a0d3f30e7cff5dfb7325/OPTIONS.md
- Verify actual current source modules, Function Models and dependency graph at a pinned revision starting from the repository and its workspace Cargo.toml; do not invent a public reusable API from the docs.
- Tree-sitter Rust API: https://docs.rs/tree-sitter/latest/tree_sitter/
- C++ Rust grammar: https://docs.rs/tree-sitter-cpp/latest/tree_sitter_cpp/ ; https://github.com/tree-sitter/tree-sitter-cpp
- Tree-sitter docs: https://tree-sitter.github.io/tree-sitter/
- clang-tidy catalog: https://clang.llvm.org/extra/clang-tidy/checks/list.html
- clang-tidy branch-clone example: https://clang.llvm.org/extra/clang-tidy/checks/bugprone/branch-clone.html
- C++ Core Guidelines error handling (E.1, E.27 and related): https://isocpp.github.io/CppCoreGuidelines/CppCoreGuidelines#S-errors
- C++ expected design proposal P0323R12 (historical design context, validate actual library semantics): https://www.open-std.org/jtc1/sc22/wg21/docs/papers/2022/p0323r12.html
- Cppcheck manual: https://cppcheck.sourceforge.io/manual.html
- Korsai: https://github.com/PfauLabs/korsai
- sloplint: https://github.com/gosuda/sloplint/blob/main/README.md
- Desloppify: https://github.com/peteromallet/desloppify
- ast-grep: https://ast-grep.github.io/
- Git diff: https://git-scm.com/docs/git-diff ; SARIF: https://github.com/oasis-tcs/sarif-spec

Decisions to validate with the owner at M0:
1. Remaining Pathologist functions required by the fixtures and the Linux/Windows release matrix. Confirm the no-specialized-IR/no-solver dependency boundary.
2. Actual target C++ codebase conventions and custom error/result models; supported default test framework.
3. Ten P0 local rules, grammar limitations, criteria for advisory vs gate.
4. Corpus and reference hardware; agree realistic throughput after measurement.
5. Confirm dependency edge kinds, component projection, model schema and cost budget before M2; exact diff semantics and conservative dependency invalidation before M3.

**Next implementation step.** Complete the pinned parser probe, fixture expectations and dependency audit from 0.1–0.2. Then deliver the raw CLI and semantic probe on their respective tracks. Do not implement a new specialized IR or general-purpose analyzer. The initial goal is fast, explainable C++ diagnostics on real projects without compilation commands, using selected existing frontend, dependency and model assets.
