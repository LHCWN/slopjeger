# M1c · Ten local rules

[Delivery criteria](../plans/foundation.md) · [Rule contracts](../rules/error-checks.md) · [Configuration](../configuration.md)

| Package | Delivered evidence |
| --- | --- |
| 1c.1 Failure paths | `errors.failure-as-success` reports one return for a recognized failure guard or catch. The matrix distinguishes exact expected and status success, configured logging, possible recovery and nested functions. `errors.mixed-domain-channels` pairs an escaping configured domain exception with an explicit error return. Local catches, infrastructure exceptions, named boundaries and unreachable constant branches have controls. |
| 1c.2 Results and stubs | `errors.ignored-result` checks a selected call or adjacent overwrite and cites its model or visible `[[nodiscard]]` declaration. `errors.placeholder-success` pairs a standalone stub marker with unconditional success. The controls include void casts, actual uses, unmodeled integers, mocks and markers with a failure return. |
| 1c.3 Stabilization | The rule matrices exercise 184 cases across five syntax rules and five opt-in local rules. The shared standalone fixture reports all ten with complete coverage and byte-identical one- and four-worker JSON. Tests cover budget limits, suppressions, exact byte ranges and zero preprocessing when the local rules are excluded. |

## Reproduce

```sh
cargo test --locked -p slopjeger-core --test syntax --test local
cargo test --locked -p slopjeger-cli --test cli
cargo test --workspace --locked
cargo fmt --all --check
cargo clippy --workspace --all-targets --all-features --locked -- -D warnings
python3 tools/validate-report-schema.py
git diff --check
```

Run the ten-rule demo from a scratch directory with the runtime PATH empty. The fixture has three C++ files and project policy.

```sh
cargo build --locked -p slopjeger-cli
binary="$PWD/target/debug/slopjeger"
fixture="$PWD/crates/slopjeger-core/tests/fixtures/local"
golden="$PWD/crates/slopjeger-cli/tests/fixtures/golden/local-rules.json"
demo="$(mktemp -d)"
cp "$fixture/api.hpp" "$fixture/main.cpp" "$fixture/gtest.cpp" "$demo/"
cp "$fixture/policy.toml" "$demo/.slopjeger.toml"
rule_ids="bug.branch-clone,bug.empty-catch,bug.chained-comparison,simplify.redundant-return,tests.trivial-assertion,errors.lossy-conversion,errors.failure-as-success,errors.mixed-domain-channels,errors.ignored-result,errors.placeholder-success"
(cd "$demo" && env -i PATH= "$binary" check . --only "$rule_ids" --strict-coverage --format json) > "$demo/report.json"
cmp "$demo/report.json" "$golden"
```

The command exits 0 with ten advisory findings and three fully analyzed files. With the default profile it reports five syntax findings with zero preprocessing runs. With all checks and `--max-file-bytes=256 --strict-coverage`, two files are skipped and the command exits 2. The GoogleTest fixture remains eligible and produces its finding. [Expected report](../../crates/slopjeger-cli/tests/fixtures/golden/local-rules.json)

## Cold process baseline

Linux x86-64 under WSL2, Ryzen 7 8845HS, Rust 1.95.0. Release builds used one worker and 25 fresh processes per row after one warm-up. The OS page cache was warm. Peak RSS is max process RSS in KiB from GNU time. The stage rows are cumulative within each process. They include fixture construction and inventory and report process high-water marks.

```sh
cargo build --locked --release -p slopjeger-core --example local_stages
probe="$PWD/target/release/examples/local_stages"
for stage in raw preprocess parse lookup syntax all; do
  /usr/bin/time -f '%M KiB peak RSS' "$probe" "$stage"
done
```

The generated corpus contains 130 files and 295,569 bytes. It repeats the common fixture and adds adjacent conversion candidates to each entry. The lookup row selected 4,224 calls. The five-rule scan reported 513 findings. The ten-rule scan reported 5,249 and serialized 7,911,661 bytes of JSON.

| Workload | Median | p95 | Peak RSS |
| --- | ---: | ---: | ---: |
| Raw parse | 46.7 ms | 51.9 ms | 7,296 KiB |
| Preprocessing | 9.1 ms | 10.7 ms | 4,224 KiB |
| Preprocessing and semantic parse | 75.1 ms | 82.0 ms | 7,552 KiB |
| Preprocessing, semantic parse and call lookup | 156.1 ms | 163.7 ms | 7,552 KiB |
| Five syntax rules and JSON report | 82.1 ms | 86.3 ms | 9,216 KiB |
| All ten rules and JSON report | 456.1 ms | 474.9 ms | 25,856 KiB |

The standalone release CLI fixture above took 6.22 ms median and 7.13 ms p95 with a peak of 8,320 KiB. Each of 25 fresh processes used an empty PATH and produced identical JSON. These workloads measure the supported fixture shapes. The frozen pilot corpus and two-snapshot benchmark are scheduled for M4.

## Coverage and platform evidence

The five local rules remain opt-in and advisory. They use direct statements and selected single-statement branches in entry functions. Failure-as-success recognizes exact literal success and configured absolute calls to parameterless loggers. Mixed channels requires a configured domain exception and a returned error witness. Result use covers standalone calls and adjacent overwrites of built-in scalars. Scope, alias, handler and control-flow shapes outside that subset remain limited. [Error checks](../rules/error-checks.md) · [Marked stubs](../rules/placeholder-success.md)

The review tests cover recovery in logger defaults, strict coverage for unresolved loggers and status aliases, nonthrowing returns followed by unreachable statements, and handler compatibility for scalar and empty-record throws. They also exercise loop boundaries, terminating branches and try statements, and parser recovery isolated to one function. The result cases distinguish explicit success and error template IDs, cover shared and separate attribute lists and class assignment, and exercise mock comments after and inside a return.

The Linux run passed 94 workspace tests, formatting, Clippy, eight JSON schema checks and the diff check. The two locked dependency trees contain no Pathologist, specialized IR or SQLite crates. G++ 13.3 accepted the common fixture in C++23 using the actual standard headers and a test macro shim. Its only warning on the fixture was the intentional discarded `[[nodiscard]]` result.

The maintainer confirmed hosted CI for the preceding M1b increment at commit `783b842`. The maintainer also confirmed hosted CI for M1c after commit `5f0b96d`.
