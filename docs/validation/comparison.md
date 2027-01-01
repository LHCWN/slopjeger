# Competitor comparison

[Documentation](../README.md)

## Positioning against existing tools

These are hypotheses for evaluation. Verify coverage per version and configuration before making comparative claims.

| Tool | Existing strength | Implication for SlopJeger |
| --- | --- | --- |
| [clang-tidy](https://clang.llvm.org/extra/clang-tidy/) | Compiler-backed diagnostics and fix-its with precise C++ semantics where compiler configuration is available | Reuse check ideas, not the compiler; do not replace accurate compiler-backed checks with unreliable heuristics |
| [Cppcheck](https://cppcheck.sourceforge.io/manual.html) | C/C++ analysis, including manual file/directory runs without a compilation database | Lack of compile commands is a convenience, not unique novelty |
| [Korsai](https://github.com/PfauLabs/korsai) | Rust compiler-backed structural analysis and agent-oriented diagnostic contracts | Take inspiration from meaningful software defects and actionable evidence |
| [sloplint](https://github.com/gosuda/sloplint/blob/main/README.md) | Multi-language syntax-based linting, including C++, baseline/ratchet and agent workflows | Important direct comparator; verify actual C++ rules, whether extension/reuse is viable, and where deeper C++ knowledge adds value |
| [ast-grep](https://ast-grep.github.io/) | Structural queries and lint rules on Tree-sitter | Consider using its pattern ideas for simple checks; additional local/project facts justify a dedicated engine |
| [Desloppify](https://github.com/peteromallet/desloppify) | Mechanical checks combined with subjective LLM-assisted review, including C++ support | Focus on fast local deterministic analysis, not an opaque or subjective quality score |

Do not claim that no competing tool detects a given pattern. Build and test a small capability matrix with concrete C++ examples. The project direction is a specialized independent C++ linter using our existing Pathologist know-how; use other tools as baselines and sources of useful checks. Measure sloplint on the same examples and record its rule settings. Do not spend M0 on implementing another multi-language framework or on a fork decision unrelated to our existing frontend.

## Initial local smoke run

Run `sh tests/comparison/run.sh` from the repository root. The [script](../../tests/comparison/run.sh) pins the enabled check groups and C++17 mode. The [fixture](../../tests/comparison/local.cpp) contains three pairs. The following observations apply only to this invocation.

| Case | clang-tidy 18.1.3 | Cppcheck 2.13.0 | SlopJeger 0.1.0 (`628ec9709756`) |
| --- | --- | --- | --- |
| Identical branches / distinct returns | `bugprone-branch-clone` / silent | Both silent | `bug.branch-clone` / silent |
| Chained comparison / explicit conjunction | `bugprone-chained-comparison` / silent | Both silent | `bug.chained-comparison` advisory / silent |
| TODO and unconditional true / plain constant | Both silent | Both silent | `errors.placeholder-success` / silent |

clang-tidy ran only the two named checks. Cppcheck ran warning, style and performance groups. This smoke sample records observations for six functions and three configured SlopJeger rules. The SlopJeger scan completed with full coverage and three advisory findings at lines 3, 12 and 17. The three negative controls produced zero findings. The [pilot benchmark](M4.md) records coverage and performance separately.

```sh
cargo run --locked --release -p slopjeger-cli -- check --root tests/comparison \
  --only bug.branch-clone,bug.chained-comparison,errors.placeholder-success --format json
```

## sloplint control

With [sloplint 0.3.0](https://github.com/gosuda/sloplint/releases/tag/v0.3.0) on PATH the same script copies only the fixture into an empty project, runs `sloplint init` and checks both profiles. The Linux x86-64 release archive SHA-256 was `c63341f3242cbc1ccade7a2972b6e5e078ce703215d3d5526c176de74fdd5605`.

Both runs analyzed one file and skipped zero. Standard returned zero findings. Strict returned four informational findings. It flagged redundant else branches at lines 4 and 9 and consecutive primitive parameters at lines 12 and 13. Both observations applied equally to positive and control functions. Neither identified the specific branch equality or comparison defect. All tools were silent on the TODO example under the tested settings.

## Comparison protocol

- M0–M1. Pin tool versions, commit, OS, flags, working directory and file manifest. Capture stdout, stderr and exit status. Keep sloplint as the direct agent-workflow comparator. Run stock profiles and separately labeled custom ast-grep patterns. Mark unavailable tools unrun.
- M2. Supply equivalent component rules when expressible. Compare direct vs indirect dependencies, conditional cycles, legitimate adapters and near-clones. Include an architecture-specific baseline using a small independent reference traversal on hand-labeled graphs.
- M3. Replay base/current pairs for weakened tests, moved clones, a header-only regression and a new waiver. Record native diff support separately from results obtained by subtracting full scans. Use Korsai and Desloppify only on supported inputs and modes. Keep subjective review separate.
- M4. Freeze configurations before evaluating held-out repositories. Run source-only and configured builds separately. Attribute setup and compilation time explicitly. Record accepted inputs, comparison denominators, wall time and peak memory alongside [field precision](benchmarks.md).

One row per tool, configuration and case should contain expected issue, actual rule ID, primary span, witness, disposition, unsupported reason and reviewer. Match by defect and site. Distinguish clean negatives, missed positives, unsupported inputs and tool failures. Blind-review disagreements where practicable.
