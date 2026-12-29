# M1b · Frontend context and source-origin progress

[Delivery criteria](../plans/foundation.md) · [Frontend contract](../architecture/frontend.md)

The first M1b package adds a bounded preprocessing entry point to slopjeger-core. Each translation unit starts from its own root and explicit define set. Literal include resolution uses the ordered roots and snapshot inventory. The result carries selected conditional arms, active include sites, original spelling, macro invocation ranges and budget counters.

## Reproduce

```sh
cargo test --locked -p slopjeger-core --test preprocess
cargo test --workspace --locked
```

The [integration fixture](../../crates/slopjeger-core/tests/fixtures/preprocess/) includes the same header from two translation units with opposite `FEATURE` values. One maps the `Result` declaration to its original bytes and the other maps the `Optional` declaration. A forwarding macro in the shared header maps its generated call to the original invocation, replacement list and argument. Equivalent occurrences produce equal origin keys, while the active declaration can distinguish observations that differ across configurations. The test suite also exercises include ordering, provider parity, CRLF, exclusion, missing inputs, budget stops and parser recovery.

On Linux with Rust 1.95.0, all 51 workspace tests passed, including 17 preprocessing integration tests. Formatting, Clippy and all five golden report schema checks passed. G++ 13.3 in C++17 mode compiled the fixture with both `FEATURE=0` and `FEATURE=1` and confirmed each overload's return type. G++ in C++23 mode also checked conditional selection, macro redefinition and bare macro names, EOF comments, and literal includes. Hosted CI evidence is pending.

## Scope

The supported define values are decimal integers. The frontend handles literal includes with spaces, conventional include guards, `#pragma once`, simple conditional expressions, C++23 `#elifdef` and `#elifndef`, decimal object macro expansion and single-argument qualified forwarding macros. The context treats ordinary unspecified macros as undefined. Platform predefines such as `_WIN32`, `_MSC_VER` and `_MSVC_LANG` require a known value or explicit `#undef` when consulted. Traversal through `..` requires snapshot evidence of each directory the path leaves.

Compound conditions, generated include names, nested expansion and token pasting require more frontend coverage. Continuations between directive tokens are supported. Bare CR line endings, split tokens, continuations in ordinary code, and function-macro calls that span logical lines report a gap.

A gap carries its reason and original source location. The frontend exposes the emitted prefix for inspection and withholds a tree for incomplete preprocessing. Parser errors in a fully preprocessed unit remain visible in the returned tree. The syntax CLI still uses the raw frontend. Production lookup, model selection, rule-level deduplication and the end-to-end diagnostic are subsequent work packages.
