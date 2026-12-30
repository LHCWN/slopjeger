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

## Fingerprints and baselines

Canonical hash of rule ID/version plus normalized relevant evidence, stable function/statement anchor and occurrence disambiguation. Exclude raw line number; ensure distinct nearby findings cannot suppress each other. Fingerprints are best-effort stable, not immutable across every rewrite or change in rule version. Use explicit versioning and test normalized insertion, line shifts, rename and changed evidence.

Baseline stores known fingerprints, schema/rule/config provenance; it is different from component policy. Write only on explicit command. Stale/malformed/incompatible baselines must be surfaced; do not suppress new debt after changing a rule's semantics by accident. An audit mode can show suppressed/baselined findings. Include reference path, scope, content/date information only as required; avoid leaking absolute host paths.

### Matching procedure for the first release

1. Freeze one effective current analysis plan for both sides. Read base policy separately for audit. Build independent inventories, including deleted base headers. Never fall back to a worktree header for a missing base include. Disable external filters, text conversions and lazy network fetches. Compare against final on-disk bytes even if the index differs.
2. Pair paths by identity, then by unique exact-content rename, then by unambiguous matching declaration and normalized body evidence for edited moves. Retain old and new paths. Treat competing move candidates as uncertain.
3. Within each pair, group by rule ID/version, logical enclosing symbol, normalized site and material evidence. Use canonical length-delimited fields and a versioned stable digest. Exclude presentation strings, offsets, worker IDs and snapshot IDs. Match occurrences one-to-one using neighboring anchors. Two identical old findings and three current ones leave one excess occurrence. If its location is indeterminate, show the count and candidate sites as advisory.
4. Classify as unchanged, introduced, resolved or uncertain. Require a changed site or a changed evidence chain for introduction. A lost analysis capability cannot prove resolution. Missing mandatory snapshot data yields exit 2. Local ambiguity remains visible and nonblocking. Emit history-specific findings separately and deduplicate overlapping observations.
5. Baseline mode consumes recorded occurrence counts using the same matching rules within recorded paths. Without Git history, moved paths require review. Reject incompatible schema, scope, model, configuration or rule versions with exit 2. Report unused entries as stale. Write atomically on explicit request only. Reject combined `--baseline` and `--diff` in v1 to keep one comparison authority per run.

## Performance architecture

First optimize per-run reuse, efficient indexing and bounded workers. Measure before introducing persistent cache or daemon. Source-only Tree-sitter parsing is not equivalent to instant global analysis.

When a project index is in use, add a compact persistent **file summary cache** if actual benchmarks justify it:
- key: file content digest + frontend/preprocessor/grammar version + fact schema/extractor version + effective include/define context, dependency inputs and model/config settings;
- retain compact facts, not borrowed nodes or full AST for all files;
- recompute dependent component/clone aggregates and graph projections on changed files; invalidate dependent source/TU summaries on include/define/header-context changes and symbol/overload candidate-set changes. If dependency evidence is incomplete, rebuild affected indexes conservatively; invalidate rule results when peer evidence changes;
- corruption, stale cache or write permission issue falls back to uncached scan; atomic cache writes;
- identical results and coverage with/without cache; bounded memory. Cache never mutates source and is not authoritative.
- Tree-sitter incremental parsing only helps with retained old tree and exact edits in one process. Separate CLI processes need summary reuse rather than magic incremental CSTs. Use relevant reverse dependency queries for invalidation, but fall back to a complete rebuild if affected scope is uncertain. Long-lived server/IDE integration is later.
