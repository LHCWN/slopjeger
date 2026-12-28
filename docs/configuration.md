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
profile = "slop"
fail_on = "warning"

[rules."bug.branch-clone"]
enabled = true
blocking = false
```

Exclusions and GoogleTest paths are case-sensitive root-relative globs using forward slashes. Match names as they appear on disk, including literal percent signs. `*` and `?` match within one path component. A whole-component `**` matches across directory levels. A match on a directory applies to its descendants. `.slopjegerignore` adds one exclusion glob per line and accepts blank lines and lines starting with `#`. The scanner skips `.git` and symbolic links encountered during discovery. Inventory counts a pruned directory once.

The `minimal` profile selects branch clones, empty catches and chained comparisons. `slop` and `strict` select all five preview rules. Per-rule `enabled` settings override profile selection. `--only` replaces the enabled set. All five rules are advisory, including when a rule has `blocking = true`. `--strict-coverage` returns 2 for eligible files with partial analysis or skipped input.

A suppression is a standalone, single-line C++ comment with one registered rule ID and a nonblank reason. It matches a finding whose primary span starts on the immediately following physical line.

```cpp
// slopjeger-ignore-next-line[bug.branch-clone]: cases will be extended independently
```

The report records matched, stale, disabled and unverified suppressions. An unmatched directive in partially analyzed source is unverified. Malformed active directives and unknown configuration keys or rule IDs fail with exit 2. The scan supports the keys in the example and `scan.cpp_standard`, which is recorded in the report. Syntax matching uses the same grammar across standard settings.

## Proposed pilot settings

Later milestones add semantic and architectural settings to the configuration.

```toml
[scan]
exclude = ["third_party/**", "build/**", "**/generated/**"]
cpp_standard = "unknown"  # do not prescribe new-standard features if unknown
max_file_bytes = 4000000

[frontend]
include_paths = ["include"] # optional
defines = ["FEATURE_X=1"] # optional; not required to scan

[lint]
profile = "slop"
fail_on = "warning"

[rules."errors.lossy-conversion"]
enabled = true
blocking = false

[errors]
inference = "advisory"
min_peer_functions = 6
min_dominant_ratio = 0.8

[[errors.components]]
name = "storage"
paths = ["src/storage/**", "include/storage/**"]
domain_contracts = ["expected"]
allow_absence = true
enforce = false

[[errors.components]]
name = "legacy_c"
paths = ["src/c_api/**"]
domain_contracts = ["status", "out-parameter"]
boundary = true

[[models.types]]
type = "my::Result"
contract = "expected"

[[models.types]]
type = "my::Status"
contract = "status"
success = "method:ok" # proposed explicit convention: .ok() == true

[[models.functions]]
name = "my::io::read"
parameter_types = ["my::Buffer&"]
contract = "status"
success = "zero"

[[architecture.components]]
name = "storage"
paths = ["src/storage/**", "include/storage/**"]

[[architecture.components]]
name = "transport"
paths = ["src/transport/**"]

[[architecture.forbidden_edges]]
from = "storage"
to = "transport"
kinds = ["include", "direct-call"] # explicit relation-specific policy
```

Config schemas are proposals; choose a small explicit set of supported model forms and relation-specific architecture policies during implementation. Preprocessing configuration and model version are part of coverage and reproducibility. Reject ambiguous overlapping component policy, invalid model scope, unknown keys/rules, mismatched types and invalid glob patterns. If a config is absent, built-in checks still run. Configured component boundaries/models do not suppress unrelated local errors.

Inline suppression should require a specific rule and reason, for example:

```cpp
// slopjeger-ignore-next-line[errors.lossy-conversion]: public lookup intentionally hides errors
```

Test the suppression contract in [diagnostics and enforcement](diagnostics.md). Do not claim a finding was fixed when it was suppressed. Agent output must expose suppression or policy changes relevant to a diff.
