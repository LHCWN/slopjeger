# Git history, baselines and caching

[Documentation](../README.md)

## Explicit diff semantics (M3)

`check . --diff <revision>` should report **new findings attributable to changes** and historic convention/test/suppression diagnostics, not every pre-existing warning on newly touched lines. First correct implementation can afford full current + base summary/rule evaluation; speed optimization follows measurements.

- Resolve the explicit revision; compare it to current worktree (tracked staged + unstaged changes, eligible untracked files according to documented behavior). Do not silently calculate another merge base. Separate staged-only mode is backlog; never conflate staged content with worktree.
- Enumerate relevant files from the Git repository and current scope. Preserve repository path bytes and read base blobs without changing the checkout or index. Handle additions, deletions, renames, spaces, Unicode, invalid paths and missing revisions. Repository access uses local readers without running hooks, build scripts or user code.
- Evaluate both under the same selected rule/model/exclusion configuration for ordinary finding comparison, so a changed config is not misreported as a changed source finding. Separately compare recognized lint suppression/policy configuration and historical conventions using explicit base observations. Document handling of changed config and policy.
- Match findings by versioned fingerprint and semantic anchor; use validated rename mapping and occurrence disambiguation. Line shifts/formatting alone should not make a finding new. If ambiguous, show uncertainty rather than silently suppressing or claiming introduction.
- New findings can occur on unchanged lines/files when changed evidence creates a violation (a newly resolved clone peer, changed component contract, changed overload set, newly cyclic dependency edge, etc.). Require actual linkage to changed evidence; do not simply intersect reported line with diff hunks or report unrelated old debt.
- For history-only rules (test weakening, convention drift, new suppression), use actual base/current comparison and report the historical evidence. Historical analyses must not read new files as if they existed at base.

Fallback: if a requested base is inaccessible or comparison incomplete, report the problem and relevant coverage; no silent conversion to a successful "clean diff." Normal scan and local rules remain independent of Git.

### Git snapshot scans

The core library's `scan_git_snapshots` runs full scans of the selected commit and worktree with one supplied set of settings and one root-relative selection. Callers can select a file that exists on either side, including a deleted input. Each side has its own inventory, include context, findings and coverage. Git resolves the requested expression first and then peels the resulting object to the full commit ID.

The snapshot uses `gix` to read the local repository in-process. The base opens historical subtrees when they intersect the selected scope or supply include context. Analyzer exclusions prune the walk before those trees are read. The worktree reads final disk bytes from tracked paths in the index and untracked paths admitted by Git ignore rules, including configured global ignore rules. A tracked path remains eligible when ignored, and a missing worktree file is absent from that inventory. A parent inferred from a Git path permits traversal when it is a directory. Scoped discovery reconciles a unique case-only move of a file, directory or scan root. Gitlinks use the same spelling check when pruning worktree descent. Gitlinks and embedded repositories supply no source files. Both sides apply the configured analyzer exclusions and byte limits.

An eligible historical filename that the host cannot represent is counted as skipped with its original path bytes escaped where needed. Missing blobs remain in the base inventory and cause read errors for the affected source and any entry that needs it. Unreadable historical subtrees, worktree paths and ignore inputs produce discovery errors scoped to the affected paths. An uncertain match in an earlier include root yields a coverage issue on its caller before lookup can reach a later root. A positional scan reports discovery gaps within its selection and reports any additional gaps encountered while resolving its includes. Error convention inference checks discovery gaps against each family's paths. Byte totals count known sizes.

The [M3 validation report](../validation/M3.md) tracks library, command-line and comparison evidence.

M5 adds protected CI with a trusted effective analysis plan and separate auditing of candidate policy, including inline waivers. [Protected policy design](../plans/rule-extension.md#protected-policy-and-report-compatibility)

## Compare findings and record a baseline

```sh
slopjeger check . --diff HEAD --format json
slopjeger check . --write-baseline slopjeger-baseline.json --format json
slopjeger check . --baseline slopjeger-baseline.json --format json
```

Run baseline creation and application with the same source selection and effective settings. Baseline file arguments resolve from the working directory. An explicit write records visible findings from a complete, error-free scan and atomically replaces the destination. Baseline reads and writes have a 16 MiB file size limit. A scan failure or oversized output leaves the destination intact. The baseline records the schema, identity algorithm, tool and rule versions, effective configuration digest, normalized selection, and one record per occurrence. Occurrences store root-relative paths for the finding and its evidence. An oversized, malformed or incompatible input fails with exit 2. Identity version 2 requires regeneration of version 1 baselines. Applying a baseline only reads it. The JSON audit lists stale entries, including their recorded paths. The three comparison options are mutually exclusive.

The comparison identity uses versioned, length-delimited fields for the rule ID and version, normalized source tokens, enclosing declarations and related source evidence. It preserves literal spelling, preprocessor arms and the roles of related locations. Architecture findings also carry the resolved dependency target, relation and components. The original byte-range fingerprints remain available to link findings, suppression entries and audit sites within a report.

### Matching procedure for the first release

1. Run both sides under the effective worktree settings, including command-line overrides. The audit names root policy files whose bytes changed. Base policy bytes are read for that audit without applying them. Compare observations on both sides, including findings hidden by inline suppressions, so adding or removing a waiver alone preserves source identity.
2. Pair exact paths first, then unique exact-content moves, then unique moves with a matching declaration and normalized body. A declaration alone can flag a possible move for review. Keep both source paths when a pair has moved. Infer moves within the selected inventories where discovery supports absence on the opposite side.
3. Group occurrences by matched path and comparison identity. Equal multiplicities consume each other. With unequal multiplicities on both sides, keep the candidates advisory and report the excess count. An inserted copy can inherit the old site's neighboring statements even when the original remains.
4. Report a new occurrence when its normalized site, a related witness or its resolved dependency target changed. A unique normalized site with verified coverage on both sides can gain a finding or change its evidence association even when the selected witness's text already existed at base. Repeated sites that cannot be paired individually remain uncertain. Check coverage at the finding and the paths its evidence depends on. A discovery gap without a known path applies across that side of the comparison. Operational failures on either side yield exit 2. Unsupported or unreported evidence chains can leave a finding uncertain. Raw preprocessing fragments that cannot be parsed as C++ retain their original spelling.
5. Baseline application uses occurrence matching within each recorded path. Moved findings require review as possible new debt. Baseline entries with no candidate are stale when coverage of their source and evidence supports that conclusion. Clone groups also require coverage of potential peers across the production scope. Convention findings consult the coverage of their configured families.

Comparison retains a per-run copy of bytes read by each scan and parses additional raw syntax on demand for matching and review. A lazily built index bounds witness searches to scopes with the matching anchor. Stage counts cover the original analysis scans.

### Project history findings

Select `errors.strategy-drift`, `architecture.new-component-cycle` or `design.duplicate-new-helper` with `--diff <revision>` and a project-wide selection. These advisory rules are opt-in and require a base. The engine retains the configured cohort observations, cycle projections or helper definitions needed by the selected rules. Each history rule proves its own change before recording an introduced finding. Its occurrence identity incorporates normalized base evidence when available. A matching inline suppression in the worktree is recorded in the comparison audit. The JSON `base_locations` refer to `comparison.base_revision`, and `related_locations` refer to the worktree. [Replay and limits](../validation/M3.md#project-history-replay)

A cycle waiver records a match once it applies in every observing context. Helper review evaluates coverage against test-path patterns using the native path or the original Git path bytes.

### Test and suppression review

```sh
slopjeger check . --diff HEAD --only tests.assertion-regression,review.new-suppression --format sarif
```

`tests.assertion-regression` pairs unique GoogleTest definitions using the normalized test declaration and enclosing scope. It recognizes a direct assertion replaced with literal true when the other statements match. It also recognizes a pure deletion of all direct modeled assertions. Both matched test files must have complete coverage. A positional scan requires a paired file. A cross-file match outside those pairs also requires a full search and coverage of potential counterpart paths. Conditional tests, redefined assertion macros, competing identities and rewrites that transfer test behavior to a new helper fall outside the supported comparison.

`review.new-suppression` audits each added or retargeted registered next-line directive. The audit keeps the current directive, its reason and any finding fingerprints it matched, including findings hidden from the normal list. It compares the paired file, enclosing scope, rule, reason and the normalized syntax beginning at the first token of the next physical line. A wrapped target keeps its identity. Unchanged token order distinguishes identical statements after comment or whitespace edits. An increase among indistinguishable directives shows all current candidates with the excess count and an uncertain state. When other source tokens also change, equal multiplicities at indistinguishable sites can hide a retargeting. A next-line waiver for this rule hides its finding and records the finding's fingerprint and suppressed status in the audit. Both rules are advisory and require `--diff`. Changes to recognized root policy files are listed separately by path. [Replay](../validation/M3.md#review-and-export-replay)

A directive in an unpaired file remains uncertain when base coverage is incomplete, since an uncovered base file might hold its prior occurrence. A paired file uses coverage at its own base path.

## Performance architecture

First optimize per-run reuse, efficient indexing and bounded workers. Measure before introducing persistent cache or daemon. Source-only Tree-sitter parsing is not equivalent to instant global analysis.

When a project index is in use, add a compact persistent **file summary cache** if actual benchmarks justify it:
- key: file content digest + frontend/preprocessor/grammar version + fact schema/extractor version + effective include/define context, dependency inputs and model/config settings;
- retain compact facts, not borrowed nodes or full AST for all files;
- recompute dependent component/clone aggregates and graph projections on changed files; invalidate dependent source/TU summaries on include/define/header-context changes and symbol/overload candidate-set changes. If dependency evidence is incomplete, rebuild affected indexes conservatively; invalidate rule results when peer evidence changes;
- corruption, stale cache or write permission issue falls back to uncached scan; atomic cache writes;
- identical results and coverage with/without cache; bounded memory. Cache never mutates source and is not authoritative.
- Tree-sitter incremental parsing only helps with retained old tree and exact edits in one process. Separate CLI processes need summary reuse rather than magic incremental CSTs. Use relevant reverse dependency queries for invalidation, but fall back to a complete rebuild if affected scope is uncertain. Long-lived server/IDE integration is later.
