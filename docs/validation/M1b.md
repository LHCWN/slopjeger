# M1b · Preprocessing, lookup and lossy conversion

[Delivery criteria](../plans/foundation.md) · [Frontend contract](../architecture/frontend.md)

| Package | Evidence |
| --- | --- |
| 1b.1 Context and origins | Separate translation units and define sets, ordered include lookup, original spelling and invocation ranges, coverage gaps and budget counters. |
| 1b.2 Lookup and models | The direct-call fixture selects the active expected or optional overload and a separately configured integer status overload. Namespace, receiver, parameter, competing declaration and missing include controls exercise abstention and unmodeled calls. |
| 1b.3 End-to-end rule | The advisory CLI check reports the original return, selected declaration, binding, guard, and macro invocation and replacement list. Changing the selected overload to optional produces complete coverage with no finding. Removing the declaration produces a localized `no_call_candidate` issue. |

## Reproduce

```sh
cargo test --locked -p slopjeger-core --test preprocess
cargo test --locked -p slopjeger-core --test lookup
cargo test --locked -p slopjeger-cli --test cli lossy_conversion
cargo test --workspace --locked
```

The [integration fixture](../../crates/slopjeger-core/tests/fixtures/preprocess/) includes the same header from two translation units with opposite `FEATURE` values. One maps the `Result` declaration to its original bytes and the other maps the `Optional` declaration. A forwarding macro in the shared header maps its generated call to the original invocation, replacement list and argument. Equivalent occurrences produce equal origin keys, while the active declaration can distinguish observations that differ across configurations. The test suite also exercises include ordering, provider parity, CRLF, exclusion, missing inputs, budget stops and parser recovery.

On Linux with Rust 1.95.0, all 51 workspace tests passed, including 17 preprocessing integration tests. Formatting, Clippy and all five golden report schema checks passed. G++ 13.3 in C++17 mode compiled the fixture with both `FEATURE=0` and `FEATURE=1` and confirmed each overload's return type. G++ in C++23 mode also checked conditional selection, macro redefinition and bare macro names, EOF comments, and literal includes. Hosted CI evidence is pending.

The [lookup fixture](../../crates/slopjeger-core/tests/fixtures/lookup/) feeds the already preprocessed translation unit into the core lookup API. With `FEATURE=1`, `OPEN(path)` selects `io::open(Path const&, int) -> std::expected<Value, Error>`. With `FEATURE=0`, the corresponding overload returns `std::optional<Value>`. The test verifies the original include literal, selected declaration, invocation and replacement-list bytes. A second overload, `io::open(char const*) -> int`, uses a configured zero-success contract. The tests cover a different namespace, a member call, a different pointer type, an ambiguous same-arity call, a changed default argument, a local shadow, an unrelated malformed function and a missing header. Conflicting status models fail validation after signature normalization.

G++ 13.3 in C++23 mode accepted both lookup fixture configurations. With the actual standard headers in place of the fixture stand-ins, compiler assertions confirmed the expected, optional and integer return types.

The lookup increment passed all 73 workspace tests on Linux with Rust 1.95.0. Formatting, Clippy, all five JSON golden schema checks and the diff check passed. The locked dependency and feature trees contain no Pathologist, specialized IR or SQLite crates. Rust 1.90 and Windows runs for this increment, and hosted CI evidence, are pending.

The review regressions cover callback parameters, defaults accumulated across declarations, empty parameter lists spelled `(void)`, unrelated namespace definitions and parser recovery confined to an initializer. They also verify pointer qualification and rejection of extra syntax in configured types. G++ 13.3 in C++17 mode accepted the callback, unrelated-namespace and pointer probes and confirmed ambiguity in the three default-argument and zero-argument overload probes.

The indexed lookup tests exercise namespace reopenings and errors on both sides of the lookup position. They also cover ellipses in default strings and comments, scoped enums, and registry validation of `void` and storage-class specifiers. On a 63,841-byte snapshot with 2,000 record overloads, the optimized probe took 6.47 seconds before indexing and 11.8 ms with the index. A repeated lookup took 9.8 ms. These timings exclude preprocessing and parsing and include index construction on the first lookup.

```sh
cargo test --locked --release -p slopjeger-core --test lookup resolves_a_large_record_overload_set -- --nocapture
```

## Preprocessing scope

The supported define values are decimal integers. The frontend handles literal includes with spaces, conventional include guards, `#pragma once`, simple conditional expressions, C++23 `#elifdef` and `#elifndef`, decimal object macro expansion and single-argument qualified forwarding macros. The context treats ordinary unspecified macros as undefined. Platform predefines such as `_WIN32`, `_MSC_VER` and `_MSVC_LANG` require a known value or explicit `#undef` when consulted. Traversal through `..` requires snapshot evidence of each directory the path leaves.

Compound conditions, generated include names, nested expansion and token pasting require more frontend coverage. Continuations between directive tokens are supported. Bare CR line endings, split tokens, continuations in ordinary code, and function-macro calls that span logical lines report a gap.

A gap carries its reason and original source location. The frontend exposes the emitted prefix for inspection and withholds a tree for incomplete preprocessing. Parser errors in a fully preprocessed unit remain visible in the returned tree.

## Lookup scope

Lookup handles explicitly qualified calls in the outer body of a global free function. Arguments are named function parameters. Primitive types and empty records support conservative overload filtering. Visible same-signature declarations in the namespace contribute defaults to the same overload, with the first declaration serving as its source witness. An out-of-line redeclaration in the queried namespace can leave the overload set unresolved. A unique exact match can select a declaration when the other visible declarations are ruled out. A competing conversion, callback parameter, member call, alias, template overload, scope import or unsupported declaration can leave the call unresolved. The built-in models require the resolved standard type in the translation unit. The fixture supplies stand-ins for those declarations because preprocessing real system headers remains outside the supported subset.

## CLI exit demonstration

The tracked fixture is self-contained. Run the CLI with PATH empty from a scratch directory to compare the two reports that carry evidence.

```sh
cargo build --locked -p slopjeger-cli
binary="$PWD/target/debug/slopjeger"
fixtures="$PWD/crates/slopjeger-cli/tests/fixtures"
demo="$(mktemp -d)"
cp -R "$fixtures/lossy-conversion/." "$demo/"
(cd "$demo" && env -i PATH= "$binary" check main.cpp --only errors.lossy-conversion --format json) > "$demo/report.json"
cmp "$demo/report.json" "$fixtures/golden/lossy-conversion.json"
```

The expected overload produces one high-confidence advisory finding. Its primary range is `main.cpp` bytes `179..199`, covering `return std::nullopt;`. The selected declaration is in `include/api.hpp`. `OPEN(path)` in the entry and `io::open(x)` in the header are separate macro witnesses. Replacing only the active declaration's `std::expected<Value, Error>` result with `std::optional<Value>` gives a complete report with zero findings. Removing the active declaration gives zero findings and one `no_call_candidate` coverage issue at the original return. All three exit 0. The missing declaration exits 2 with `--strict-coverage`. [Finding report](../../crates/slopjeger-cli/tests/fixtures/golden/lossy-conversion.json) · [Unresolved report](../../crates/slopjeger-cli/tests/fixtures/golden/lossy-conversion-unresolved.json)

The CLI tests cover the direct-call equivalent, empty optional construction, the configured `int` and `bool` contracts, a nonmatching signature, an unknown write, a nested lambda, overloaded negation, and parser recovery on either side of the entry function. They also verify active suppressions, exact original ranges, separate define contexts, include exclusions and byte limits, and byte-identical one- and four-worker reports. The five default syntax checks perform zero preprocessing runs.

The check uses one explicit preprocessing context per selected entry. Included files outside positional selection can supply lookup evidence. Their functions are checked as primary locations when those files are selected as entries. The local flow check requires adjacent statements and a direct failure return. Lookup uses the bounded subset above, so unsupported preprocessing and unresolved contracts reduce coverage. [Rule contract](../rules/error-checks.md) · [Configuration](../configuration.md)

Review regressions verify that an unreadable sibling affects only entries that search it, and that a syntax finding in an affected entry and a semantic finding in a valid sibling still appear. Cases for negation distinguish declarations visible before the guard through ordinary lookup or ADL from operators in unrelated namespaces or declared after the guard. Signed literals with whitespace or comments preserve the original return range. A macro-expanded success value remains clean under strict coverage. Local declarations and lookup barriers are indexed once per function and tested with out-of-order lookups and a generated function containing 1,000 conversion candidates.

An optimized single-worker CLI run on generated functions repeating `auto rN = OPEN(path); if (!rN) return std::nullopt;` took 3.66 seconds at 2,000 pairs and 16.77 seconds at 4,000 pairs before the review fixes. After the fixes, medians of three runs were 0.124 seconds at 2,000 pairs, 0.259 seconds at 4,000 pairs, and 0.502 seconds at 8,000 pairs. These times include preprocessing, parsing and JSON output. The 2,000- and 4,000-pair reports were byte-identical before and after the fixes.

The Linux run used Rust 1.95.0. All 81 workspace tests passed, along with formatting, Clippy, seven JSON schema checks and the diff check. G++ 13.3 accepted both values of `FEATURE` in C++23 with either the fixture stand-ins or the standard headers, as well as the negation and status controls. The locked dependency and feature trees contain no Pathologist, specialized IR or SQLite crates. Windows, Rust 1.90 and the hosted workflow still need evidence for this increment. The local Rust 1.90 installation attempt could not resolve the toolchain server.
