# CLI workflows

[Documentation](README.md)

Deliver a Rust workspace containing a reusable C++ analysis library, a standalone CLI, checked-in rule documentation, test fixtures, CI and a reproducible benchmark harness. Source-only checking and text/JSON diagnostics are mandatory. SARIF, baselines and cross-revision comparison are staged below.

**Implementation decision.** Copy just the Pathologist source required for the next supported fixture into `slopjeger-core`. Adapt its imports and data types locally. Keep the original notice, record provenance and test each copy. No shared library, upstream changes, submodule, sibling checkout or Pathologist Cargo dependency is required. See [pathologist source inventory](architecture/pathologist.md) for the copy boundary.

Keep dependencies minimal; use stable Rust, compatible pinned Tree-sitter grammar and lockfile, and declare tested MSRV. Prefer reuse of audited, license-compatible existing code and independently implemented rule logic. If incorporating code or fixtures from third parties, verify licenses, preserve notices and attribution, and get approval for incompatible licensing. Do not embed private source, upload it, or use external models in the tool.

## Available checks

```sh
slopjeger check .
slopjeger check src/storage --format json
slopjeger check . --only bug.branch-clone,bug.empty-catch
slopjeger check . --only errors.lossy-conversion --format json
slopjeger check . --only architecture.forbidden-dependency,slop.duplicate-body --format json
slopjeger conventions . --format json
slopjeger rules
slopjeger explain tests.trivial-assertion
```

Use `--workers` to change parser parallelism. The JSON report uses the same ordering at every worker count. Use `conventions` to review configured error families and their peer counts. It reads the worktree and project policy. Outside-checkout reproductions are available for each stage. [Syntax preview](validation/M1a.md) · [Local semantics](validation/M1b.md) · [Project checks](validation/M2.md)

## Planned project and review workflows

```sh
# Introduced findings relative to an explicit Git base (M3):
slopjeger check . --diff HEAD --format json
slopjeger check . --diff origin/main --format sarif

# Gradual adoption in a legacy repository (M3):
slopjeger baseline write . --output .slopjeger-baseline.json
slopjeger check . --baseline .slopjeger-baseline.json

```

The examples use the final executable name. Normal scan checks the supplied worktree. Diff scan compares an explicit revision with the current worktree, including eligible untracked files; semantics are specified in [git history, baselines and caching](architecture/changes.md). CI should gate only validated high-confidence findings or explicit policies, not speculative design observations.

The executable and repository use `slopjeger`. Name the packages `slopjeger-core` and `slopjeger-cli`, with an explicit `slopjeger` binary target. The [configuration example](configuration.md) uses `.slopjeger.toml` and `slopjeger-ignore-next-line`. See [diagnostic semantics](diagnostics.md) for threshold and exit behavior.
