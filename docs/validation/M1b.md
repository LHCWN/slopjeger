# M1b · Preprocessing, lookup and models

[Delivery criteria](../plans/foundation.md) · [Frontend contract](../architecture/frontend.md)

| Package | Evidence |
| --- | --- |
| 1b.1 Context and origins | Separate translation units and define sets, ordered include lookup, original spelling and invocation ranges, coverage gaps and budget counters. |
| 1b.2 Lookup and models | The direct-call fixture selects the active expected or optional overload and a separately configured integer status overload. Namespace, receiver, parameter, competing declaration and missing include controls exercise abstention and unmodeled calls. |
| 1b.3 End-to-end rule | Pending local guard and return evidence, the rule and the CLI exit demonstration. |

## Reproduce

```sh
cargo test --locked -p slopjeger-core --test preprocess
cargo test --locked -p slopjeger-core --test lookup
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

The CLI still runs the syntax preview. Project model loading, rule-level deduplication, JSON evidence for semantic uncertainty and the flagship diagnostic remain open.
