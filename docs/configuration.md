# Project configuration

[Documentation](README.md)

Example `.slopjeger.toml` (proposed):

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
