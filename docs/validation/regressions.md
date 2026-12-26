# Future regression matrix

[Documentation](../README.md) · [Acceptance gates](testing.md)

Each planned case needs a minimal source tree, settings, expected sites, rule versions, coverage reasons and an expected exit code. Keep a negative twin differing in one fact. For history cases store base and current files and generate a temporary Git repository. Never update expected output automatically in CI.

| Gate | Input or mutation | Required assertion |
| --- | --- | --- |
| M0 parser | Parse malformed code, a valid sibling and a clean file on the same worker. Repeat with fresh workers. | Exact original spans remain identical. No recovery state leaks. |
| M0 include graph | Add an earlier search-root header with the same name. Then remove it. | Untouched callers change targets in both directions. Reverse edges never persist across snapshots. |
| M0 preprocessing | Macro defined in one header, invoked from another, token pasted from two arguments. | Show exact spelling and invocation when reversible. Otherwise abstain from editable-range claims. |
| M1a frontend | Mix invalid bytes, CRLF, non-BMP identifiers, oversized files and symlink loops. Shuffle workers and root enumeration. | Stable JSON, balanced coverage counts and no reads outside scope. Syntax-only plans perform zero semantic work. |
| M1b contracts | Change one parameter from a resolved exact type to a dependent alias or add a competing viable overload. | No confident result model survives unresolved ambiguity. Preserve evidence for unaffected calls. |
| M1c flow | Insert an unknown mutation, local recovery, early return or lambda between a guard and success. | Test separately which paths retain the failure fact. No nested-function evidence crosses scopes. |
| M2 graph | Generate small directed graphs including isolated vertices, self-loops and multiple SCCs. Compare against exhaustive reachability in tests only. | Every witness closes, cites real edges and stays in one compatible configuration. Permuting node IDs preserves results. |
| M2 boundaries | Route one path through an allowed adapter and a second through an unauthorized helper. | Report the bypass only. Splitting a component or renaming a header without policy evidence cannot manufacture a violation. |
| M2 clones | Rename locals consistently, then change binding scope or external call identity. Force a hash collision. | Only the equivalent pair groups. No unverified digest match. |
| M3 matching | Move a test, change its independent oracle into a copy of actual, then remove the relevant macro definition. | A pure move stays clean. A supported weakening links old and new evidence. Missing context is uncertain. |
| M3 history | Disable one rule, exclude a directory or add a waiver without changing C++ code. | Emit a policy audit separate from ordinary source findings. Do not label hidden debt fixed. |
| M3 graph | Add an edge inside an existing SCC, delete a header, then create a new shadowing header. | Show the newly cyclic edge. Recomputed results equal full scans for every snapshot. |
| M4 release | Run archived binaries in clean Linux and Windows environments, with Git absent for plain scans. | Validate schemas, exit codes, notices, no source writes and no runtime compiler or network calls. |

## Execution schedule

- Every change runs locked Rust tests, formatting, Clippy, local documentation checks and the applicable fast fixture groups. Run Git fixtures in isolated directories.
- Scheduled runs add parser fuzzing, reference parity, compiler-validity checks, generated graph properties and cache equivalence once those capabilities exist. Persist seeds and minimize failures.
- Release candidates rerun the [comparison matrix](comparison.md), held-out review, benchmark suite and packaging checks. Include the tool versions and coverage denominator in the evidence report.

The [M0 report](M0.md) lists what runs today. This schedule is a CI design, not an active scheduled service.
