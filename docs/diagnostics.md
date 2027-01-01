# Diagnostics and enforcement

[Documentation](README.md)

The [version 1 check report](schemas/check-report-v1.schema.json) uses byte-range fingerprints for the current scan. The syntax and semantic reports share the same envelope. Semantic findings label related locations by role. Semantic coverage issues can include a `location` in the entry or in an included file, while `path` identifies the eligible entry affected by the issue. Paths beginning with `@external:/N/` identify the original header relative to directory `N` in `active_config.frontend.external_include_paths`, starting at zero. SARIF resolves these paths against a separate URI base for each configured directory. `coverage.stages.preprocessing` counts attempted entry runs. [Syntax evidence](validation/M1a.md) · [Semantic evidence](validation/M1b.md)

In a Git diff report, `base_locations` gives original source ranges in `comparison.base_revision`. The finding's primary and `related_locations` ranges use worktree bytes. Each range is half-open and relative to its own file. A historical peer can appear in both arrays with different offsets after a worktree edit. [Project history replay](validation/M3.md#project-history-replay)

## SARIF export

The tool driver reports the display name `SlopJeger` and the identifier `slopjeger`.

Use `--format sarif` for a SARIF 2.1.0 report with the same visible findings and exit status as JSON. The run declares Unicode code-point columns and omits the leading UTF-8 BOM from columns. Regions retain original byte offsets and lengths. Worktree artifact URIs are percent-encoded and reference the canonical scan root through `%SRCROOT%` in `originalUriBaseIds`. Historical locations use `git://base/<revision>/<path>` with coordinates from the committed file.

The result's `slopjegerRange/v1` fingerprint agrees with JSON. Diff and baseline results also carry the normalized comparison identity as `slopjegerComparison/v2` when available. Introduced findings use SARIF's `baselineState: new`. Coverage, waivers, comparison groups and the summary are available in the run's property bag. Operational errors are emitted as invocation notifications. [SARIF 2.1.0 standard](https://docs.oasis-open.org/sarif/sarif/v2.1.0/sarif-v2.1.0.html) · [Replay](validation/M3.md#review-and-export-replay)

Project analysis adds the optional `project` object. It records whether the full project scope was analyzed. Depending on the enabled checks, it also includes declarations, typed edges, cycle witnesses and error cohorts. A cycle refers to zero-based indices in `project.edges`. Each cohort records coverage within its own configured paths. `coverage.stages.project_index` counts eligible entries that supplied a parsed project fragment. The `conventions` command shares the envelope and sets `mode` to `conventions`. [Project reports](validation/M2.md)

`coverage.stages.recovered_index` counts the subset of project fragments built with preprocessing gaps. `project.observed_declarations` records their written names and exact source locations. Calls from recovered fragments can be `unresolved` and omit a target. `modeled_standard_header` records the use of a standard header model or opaque dependency. A modeled include does not establish compiler-equivalent coverage. Findings based on recovered lookup or conditional syntax carry low confidence and cannot block. A Git diff treats unpaired low-confidence findings as uncertain.

The two reports returned by the core Git scan each record one snapshot in `coverage.stages.git`. Plain scans record zero. Eligible historical paths the host cannot represent appear as `unsupported_git_path` skip reasons. Missing Git blobs produce source read errors and contribute no bytes when their size is unknown. Incomplete discovery produces a `source_discovery_failed` error alongside results from readable files. Localized failures also record the affected path in coverage issues with zero known bytes. [Git snapshot evidence](validation/M3.md)

Checks with `--diff` or `--baseline` add an optional `comparison` object. The top-level findings show visible introduced and uncertain sites. Uncertain findings are advisory. The audit records occurrence groups, including matched and stale entries and the original range of each available site. `previous_count` counts earlier occurrences, including baseline records that have no source ranges. `excess_current` gives the number of current sites beyond the earlier count in that group. Where repeated occurrences are indistinguishable, the uncertain count includes all candidate sites. Suppressed sites remain in the audit and the suppression count uses the ordinary suppression summary. Diff reports also include the resolved commit, base coverage and any base errors. [Comparison and baseline commands](architecture/changes.md#compare-findings-and-record-a-baseline)

Diagnostics must be useful both to a human and to an agent. One actionable issue should not be repeated by multiple rules. Prefer primary issue plus related evidence over N similar warnings.

```json
{
  "rule_id": "errors.lossy-conversion",
  "rule_version": 1,
  "severity": "warning",
  "confidence": "high",
  "blocking": false,
  "path": "src/storage/load.cpp",
  "range": {"start_byte": 1204, "end_byte": 1224},
  "message": "A known error result is converted to an empty optional.",
  "evidence": [
    "parseConfig returns std::expected<Config, Error>",
    "the branch is guarded by !parsed",
    "the branch returns std::nullopt without propagating a typed error"
  ],
  "related_locations": [
    {"path": "include/storage/parser.hpp", "start_byte": 83, "end_byte": 141}
  ],
  "suggestion": "Check the component's error contract; preserve the error unless absence is the intended boundary contract.",
  "legitimate_if": "The caller intentionally treats all parse failures as unavailable data.",
  "fingerprint": "example-fingerprint-v1"
}
```

This is a schema example, not an actual finding. Confidence describes the strength of the observed fact, **not** the probability of a defect or AI authorship. Severity is impact; blocking eligibility is independent. A certain architectural observation may be a valid design. For source uncertainty, prefer abstention or explicit low-confidence advisory rather than escalating.

Output should include rule version/schema version, canonical path, byte and display positions, coverage, skipped reasons and active configuration. JSON/agent output is stdout-only, human progress/error details stderr. SARIF should declare and test column encoding and stable IDs. Deterministic output must not include unstable timing unless placed in explicitly optional metrics.

## Report and policy contract

- Use a versioned JSON envelope with `schema_version`, `tool_version`, `mode`, `config_digest`, `coverage`, `findings`, `suppressions`, `errors` and `summary`. Keep `rule_version` on each finding. Ship a schema and golden files for success, advisory, blocking and failure. An operational error after format selection produces a structured error and marks the report incomplete.
- Paths are root-relative with forward slashes. Preserve case and reject ambiguous collisions. Use zero-based half-open byte intervals in original bytes. Text and JSON display positions use one-based lines and Unicode scalar columns, tabs count once, CRLF counts as one newline. Report invalid UTF-8 as skipped with a reason and reversible escaped path where necessary. Convert SARIF columns explicitly and round-trip a non-BMP example.
- Record per-side counts for eligible, fully analyzed, partially analyzed and skipped files. The last three sum to eligible. Report excluded inputs separately. Text reports summarize coverage. JSON and SARIF retain per-file issues, including unsupported constructs and skipped inputs. Report empty scope explicitly.
- Resolve the project root from an explicit `--root` or the working directory. Load only its `.slopjeger.toml`. Positional paths restrict primary findings. Include dependencies from the project and configured external roots as context and label project coverage when selection is partial.
- Apply built-in defaults, selected profile, per-rule settings, then CLI overrides. `--only` replaces the enabled set and preserves rule safety restrictions. Reject unknown IDs and unsupported combinations before scanning. The [configuration example](configuration.md) illustrates the full pilot schema for the planned rule set.
- A suppression must be a standalone source comment with one registered ID and a nonblank reason. Match only primary spans starting on the immediately following physical line in the same file. Architecture findings use the directives active in each observing translation unit, including directives in selected headers activated by an includer. A finding remains visible when an observing context has no matching directive. Record all matches. Report stale directives as advisory and malformed ones as configuration errors. Strings and inactive directives cannot waive active findings.

## Profiles and exit semantics

- `minimal`: high-precision established or clearly contradictory patterns.
- `default`: the five syntax checks. Selected automatically when no profile is specified.
- `strict`: currently selects the same syntax checks as `default`. The pilot will evaluate opt-in structural and architecture checks.
- Explicit policy determines project-specific enforcement. A newly implemented rule stays nonblocking/experimental until its accuracy is demonstrated.

JSON reports use the selected name in `active_config.profile`. A report's configuration digest reflects that name. Finding fingerprints include the rule ID. When migrating profile settings, rule IDs or report consumers, use the names in the [configuration reference](configuration.md).

Apply the following precedence once after aggregation. Severity order is info, warning, error.

| Exit | Condition |
| --- | --- |
| 2 | Invalid request or failure to complete a required operation, such as opening the scan root, loading policy, reading a requested revision or writing a baseline, even if findings exist |
| 1 | At least one unsuppressed, in-scope, gate-eligible finding at or above `fail_on` after comparison and baseline filtering |
| 0 | All other completed runs, including advisory-only results and ordinary recoverable limitations |

Eligibility requires validated rule support, sufficient evidence and a profile or explicit policy permitting enforcement. An override cannot promote uncertain or inferred evidence. Default to advisory until [precision and performance](validation/benchmarks.md) passes.
