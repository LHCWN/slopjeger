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

The `minimal` profile selects branch clones, empty catches and chained comparisons. `default` is selected when no profile is specified. `default` and `strict` currently select all five syntax rules. Per-rule `enabled` settings override profile selection. `--only` replaces the enabled set. The registered rules are advisory, including when a rule has `blocking = true`. `--strict-coverage` returns 2 for eligible files with partial analysis or skipped input.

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

Quoted includes first search the including file's directory. Both include forms search `frontend.include_paths` in the listed order. Positional checks probe include paths as they encounter active directives. Paths stay inside the snapshot root and obey source exclusions and extensions. Defines accept `NAME` or `NAME=decimal` and apply separately to each selected entry. Both arrays are optional. Configured directories and system headers need to exist in the snapshot to participate in lookup.

An exact function model includes the name, all parameter types and the result type. For `contract = "status"`, `success` is an integer for `int` status and `0` or `1` for `bool` status. For `contract = "logging"`, the result type is `void` and the entry omits `success`. The failure-path check recognizes calls such as `::telemetry::log_failure()` when the selected declaration has no parameters. Default arguments may perform work before logging. An unresolved configured logging call yields a coverage issue. The validator rejects conflicting contracts for the same normalized signature.

`domain_exceptions` lists exact resolved record names for the mixed-channel check. `exception_boundaries` lists function names where both channels are intentional. A boundary applies to all overloads of the named function. Both arrays are optional. The report includes configured frontend settings and models in `active_config` and the config digest.

## Project checks

Enable project checks with `--only` or a per-rule policy. The default profiles keep these checks disabled. Project rules produce advisory findings. `errors.strategy-drift`, `architecture.new-component-cycle` and `design.duplicate-new-helper` require `--diff <revision>` and a project-wide selection for findings. A scope-limited request with `--strict-coverage` exits 2.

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

To inspect a family, run `slopjeger conventions . --format json`. The command reads the same configuration and returns observed counts, supported peer evidence and advisory findings. Positional selections show incomplete cohorts and suppress outlier inference. A scope-limited review with `--strict-coverage` exits 2 when families are configured.

Inline suppression should require a specific rule and reason, for example:

```cpp
// slopjeger-ignore-next-line[errors.lossy-conversion]: public lookup intentionally hides errors
```

Test the suppression contract in [diagnostics and enforcement](diagnostics.md). Do not claim a finding was fixed when it was suppressed. Agent output must expose suppression or policy changes relevant to a diff.

## Planned team configuration

The current config can enable or disable compiled rules globally. M5 adds local pack pins, named profiles that extend a built-in profile, explicit configuration fragments, typed rule parameters and path-specific overrides. The proposed config inspection command will show why a rule is enabled or disabled for a file and which config supplied each setting. [M5 configuration design](plans/rule-extension.md#configuration-and-rule-selection)

For the proposed file layout and commands to author and validate a user-defined rule, see the [local rule example](plans/rule-extension.md#add-a-local-rule-and-share-it).
