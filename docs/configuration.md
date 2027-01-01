# Project configuration

[Documentation](README.md)

## Syntax preview

The project root defaults to the working directory. Use `--root` to choose another directory. Relative check paths are interpreted from that root. The preview reads its optional `.slopjeger.toml` and `.slopjegerignore` there.

```toml
[scan]
exclude = ["third_party/**", "build/**", "**/generated/**"]
extensions = ["cc", "cpp", "cxx", "h", "hh", "hpp", "hxx"]
max_file_bytes = 4_000_000
gtest_paths = ["tests/**"]

[lint]
profile = "default"
fail_on = "warning"

[rules."bug.branch-clone"]
enabled = true
blocking = false
```

Exclusions and GoogleTest paths are case-sensitive root-relative globs using forward slashes. Match names as they appear on disk, including literal percent signs. `*` and `?` match within one path component. A whole-component `**` matches across directory levels. A match on a directory applies to its descendants. `.slopjegerignore` adds one exclusion glob per line and accepts blank lines and lines starting with `#`. The scanner skips `.git` and symbolic links encountered during discovery. Inventory counts a pruned directory once.

Use `scan.entry_paths` to define the files eligible for standalone checks while keeping the rest of the source tree available for includes. Filesystem discovery visits directories that can contain a matching entry. It uses the same root-relative glob syntax. An empty list selects all otherwise eligible source files. `scan.exclude` and `.slopjegerignore` apply to both entry files and include lookup. Project checks use the configured entries as their project scope.

The `minimal` profile selects branch clones, empty catches and chained comparisons. `default` is selected when no profile is specified. `default` and `strict` currently select all five syntax rules. Per-rule `enabled` settings override profile selection. `--only` replaces the enabled set. The registered rules are advisory, including when a rule has `blocking = true`.

Use `profile = "default"` or `--profile default` when updating an explicit default-profile setting. Use the current IDs `errors.placeholder-success` and `design.duplicate-body` in rule settings, `--only`, inline suppressions and report filters. Findings from these two checks receive new fingerprints because their IDs are part of the fingerprint.

A suppression is a standalone, single-line C++ comment with one registered rule ID and a nonblank reason. It matches a finding whose primary span starts on the immediately following physical line.

```cpp
// slopjeger-ignore-next-line[bug.branch-clone]: cases will be extended independently
```

The report records matched, stale, disabled and unverified suppressions. An unmatched directive in partially analyzed source is unverified. Malformed active directives and unknown configuration keys or rule IDs fail with exit 2. The scan supports the keys in the example and `scan.cpp_standard`, which is recorded in the report. Syntax matching uses the same grammar across standard settings.

## Opt-in local checks

Select a local rule with `--only` or enable it in project policy alongside the selected syntax profile. The local rules are `errors.lossy-conversion`, `errors.failure-as-success`, `errors.mixed-domain-channels`, `errors.ignored-result` and `errors.placeholder-success`.

```toml
[frontend]
include_paths = ["include"]
defines = ["FEATURE_X=1"]

[rules."errors.lossy-conversion"]
enabled = true

[models]
domain_exceptions = ["storage::LoadError"]
exception_boundaries = ["load_legacy"]

[[models.functions]]
name = "load_status"
parameter_types = ["Path const&"]
result_type = "int"
contract = "status"
success = 0

[[models.functions]]
name = "telemetry::log_failure"
parameter_types = []
result_type = "void"
contract = "logging"
```

Quoted includes first search the including file's directory. Both include forms then search `frontend.include_paths` in the listed order inside the source tree, followed by `frontend.external_include_paths`. Use the latter for SDKs, generated headers or system include directories. Each external directory must be an absolute path without `..`. Repeat `--external-include-path /path/to/headers` to append directories from the command line. For a particular toolchain, pass its standard-library, target-specific and system include directories in the order the toolchain uses them.

Project and external files can supply include context on demand without matching the entry file extensions. They share the ordinary preprocessing limits and path exclusions. The configured external directories apply to both sides of `--diff`. Use project-relative include paths for dependencies whose bytes should come from each Git revision. Defines accept `NAME` or `NAME=decimal` and apply separately to each selected entry.

The frontend follows project headers in the analyzed revision. Known standard angle-bracket spellings use built-in library models or opaque dependency facts when no project header supplies that spelling. Missing dependencies and unsupported directives leave coverage gaps. The scanner continues through available code and skips conditional groups it cannot evaluate. Unsupported `#define`, `#undef`, and `#pragma pop_macro` directives leave the affected binding uncertain until it is established again. Skipped header bodies can make any binding uncertain. Provably inactive arms preserve existing macro facts. Findings that depend on recovered syntax or lookup are advisory.

An exact function model includes the name, all parameter types and the result type. For `contract = "status"`, `success` is an integer for `int` status and `0` or `1` for `bool` status. For `contract = "logging"`, the result type is `void` and the entry omits `success`. The failure-path check recognizes calls such as `::telemetry::log_failure()` when the selected declaration has no parameters. Default arguments may perform work before logging. An unresolved configured logging call yields a coverage issue. The validator rejects conflicting contracts for the same normalized signature.

`domain_exceptions` lists exact resolved record names for the mixed-channel check. `exception_boundaries` lists function names where both channels are intentional. A boundary applies to all overloads of the named function. Both arrays are optional. The report includes configured frontend settings and models in `active_config` and the config digest.

## Project checks

Enable project checks with `--only` or a per-rule policy. The default profiles keep these checks disabled. Project rules produce advisory findings. `errors.strategy-drift`, `architecture.new-component-cycle` and `design.duplicate-new-helper` require `--diff <revision>` and a project-wide selection for findings.

```toml
[rules."architecture.forbidden-dependency"]
enabled = true

[architecture]
cycle_kinds = ["include", "direct_call"]
adapters = ["src/storage/transport_adapter.cpp"]

[[architecture.components]]
name = "storage"
paths = ["src/storage/**", "include/storage/**"]

[[architecture.components]]
name = "transport"
paths = ["src/transport/**", "include/transport/**"]

[[architecture.forbidden_edges]]
from = "storage"
to = "transport"
kinds = ["direct_call"]

[errors]
min_peer_functions = 6
min_dominant_ratio = 0.8
min_known_ratio = 0.6

[[errors.families]]
name = "storage writes"
paths = ["src/storage/**"]
operations = ["storage::store", "storage::update", "storage::erase"]
adapters = ["src/storage/transport_adapter.cpp"]
```

Component and adapter paths use root-relative glob patterns. Forbidden edges are directional and accept `include`, `direct_call`, `function_reference` and `type_use`. Cycle witnesses use the relation kinds in `cycle_kinds`. Edges incident to an adapter are excluded from the policy projection. An edge with an overlapping component assignment yields a coverage issue for each observing entry, including when the edge is in an unselected header.

An error family lists exact qualified operation names and the paths defining them. Use comparable domain operations and leave ordinary accessors and predicates outside the list. The optional adapter patterns remove matching definitions from the cohort. Each outlier is evaluated against other operations. An ambiguous overload group contributes one unknown operation. Ratio thresholds must be at most one, with dominance above one half and known coverage above zero.

To inspect a family, run `slopjeger conventions . --format json`. The command reads the same configuration and returns observed counts, supported peer evidence and advisory findings. Positional selections show incomplete cohorts and suppress outlier inference.

Inline suppression should require a specific rule and reason, for example:

```cpp
// slopjeger-ignore-next-line[errors.lossy-conversion]: public lookup intentionally hides errors
```

Test the suppression contract in [diagnostics and enforcement](diagnostics.md). Do not claim a finding was fixed when it was suppressed. Agent output must expose suppression or policy changes relevant to a diff.

## Planned team configuration

The current config can enable or disable compiled rules globally. M5 adds local pack pins, named profiles that extend a built-in profile, explicit configuration fragments, typed rule parameters and path-specific overrides. The proposed config inspection command will show why a rule is enabled or disabled for a file and which config supplied each setting. [M5 configuration design](plans/rule-extension.md#configuration-and-rule-selection)

For the proposed file layout and commands to author and validate a user-defined rule, see the [local rule example](plans/rule-extension.md#add-a-local-rule-and-share-it).
