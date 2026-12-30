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
slopjeger check . --only architecture.forbidden-dependency,design.duplicate-body --format json
slopjeger conventions . --format json
slopjeger rules
slopjeger explain tests.trivial-assertion
```

Use `--workers` to change parser parallelism. The JSON report uses the same ordering at every worker count. Use `conventions` to review configured error families and their peer counts. It reads the worktree and project policy. Outside-checkout reproductions are available for each stage. [Syntax preview](validation/M1a.md) · [Local semantics](validation/M1b.md) · [Project checks](validation/M2.md)

`default` is selected when the project and invocation omit a profile. Use `rules` to browse checks ordered by namespace and `explain <id>` for an individual rule. Configure existing checks in a table such as `[rules."bug.branch-clone"]` in `.slopjeger.toml`, or use `--only` to select IDs for a single run. Adding a new check in this version requires a Rust rule contribution and a rebuild. [Configuration](configuration.md) · [Rule categories](rules/catalog.md) · [Contributor workflow](../CONTRIBUTING.md#add-a-rule-or-report-a-recurring-mistake)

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

## Planned shared rules and security

In M5, a developer or agent will turn a recurring mistake into a rule declaration with positive, legitimate negative and unsupported cases. A pack validator will replay the fixtures and produce a digest for the local release. A project will be able to pin the pack, enable individual rules, disable them by path or disable the whole pack. Another team can reuse the same matcher with its own paths, signatures and exceptions. [Authoring example](plans/rule-extension.md#add-a-local-rule-and-share-it) · [Configuration design](plans/rule-extension.md#configuration-and-rule-selection)

The first authoring format is typed TOML over reusable C++ matchers. M5 evaluates a bounded DSL for combining supported analysis facts and a Python API for producing static packs. Both are separate decisions backed by real authoring cases. A normal scan keeps the offline Rust workflow. [Extension options](plans/rule-extension.md#rule-authoring-and-extension)

In M6, teams will opt into the `security` profile or select individual security checks. Start in advisory mode, then decide whether each rule has enough evidence for blocking. Protected CI will apply approved policy to both source snapshots and audit proposed policy changes separately. [Security delivery plan](plans/shared-rules-and-security.md#m6--security-checks)
