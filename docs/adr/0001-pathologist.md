# ADR 0001 · Copy focused Pathologist routines

[Documentation](../README.md) · [Pinned source and license](../architecture/pathologist.md)

**Accepted for M0.** Copy small, tested code paths into the consuming module. Retain the MIT notice and [record every adaptation](../../crates/slopjeger-core/THIRD_PARTY.md). Both upstream frontend crates directly require `trace-ir`. Wrapping either would retain that dependency. Maintain a separate reference checkout only for parity work.

## Dependency audit

```text
slopjeger-core
  tree-sitter 0.25.10        runtime parser
  tree-sitter-cpp 0.23.4     grammar

Pathologist reference only
  trace-cxx -> trace-preproc -> trace-ir
  trace-cxx -----------------> trace-ir
```

Reproduce the resolved product tree with `cargo tree --locked -e features` and `cargo tree --locked --target all -e normal,build,dev`. At the initial lock, the root requests the default features of both dependencies. Grammar compilation uses cc. No trace package is locked. Repeat for every copy. Check production, build and test features separately when adding optional dependencies.

## Source-level decisions

Paths below are relative to `crates/<crate>/src/` at the [audited commit](https://github.com/LHCWN/pathologist/tree/306f0cb4e991e49a17d4a0d3f30e7cff5dfb7325/crates).

| Area | Evidence | Disposition and proving example |
| --- | --- | --- |
| Discovery | trace-cxx `discover.rs` has extension tables and `has_extension_in`. Language selection calls `Language::from_path`. | Copy tables when the CLI lands. Test ambiguous .h, uppercase .C, header-only projects and explicit exclusions. Keep walking in the snapshot provider. |
| Parsing | trace-cxx `parse.rs` uses `normalize_cpp_parse_syntax_checked` before parsing. Other routines require member qualifiers from IR. | Parser setup and reset copied. Compare pointer-to-member and declaration-macro fixtures before porting individual rewrites. Reject edits without reversible offsets. |
| Include graph | trace-cxx `deps.rs` uses file probes, test partitioning and a basename fallback in `resolve_include`. | Search order and traversal adapted. Preserve ordered roots and include sites. No fallback by basename. Test a new earlier header changing an untouched caller. |
| Origins | trace-preproc `line_map.rs` stores token origins and invocation metadata. | Selected operations copied. A predecessor lookup cannot infer token end. Test pasted tokens, nested expansion and cross-file boundaries before enabling diagnostics. |
| Preprocessing | trace-preproc `conditionals.rs` describes arms. `lexer.rs` uses Language. `macros.rs` depends on Token and shared macro state. `options.rs` and `preprocessor.rs` use file probes and path canonicalization. | Try arm records and lexical helpers first. Exercise a single configured define through a real include. Isolate reads, reset state per TU and measure expansion limits before expanding scope. |
| Type spelling | trace-cxx `cpp_type_names.rs` re-exports a helper. The implementation lives in trace-ir `cpp_type_names.rs` alongside `strip_trailing_cv`. | Copy only independently tested spelling predicates. Compare pointer vs pointee cv. Never strip type qualifiers to force a model match. |
| Lookup | trace-cxx `lower.rs` functions `viable_overloads` and `rank_overloads` both read Program symbols, FnId and TypeDesc. trace-ir `symbol.rs` covers overload identity and redeclarations. | Adapt the smallest separable comparisons to local signatures. Start with exact, complete candidate sets and known argument types. Test equal arity, unknown types and same-name internal linkage. No wholesale lowering or symbol-table port. |
| Models | trace-analysis `summaries.rs` binds `FnModelSet::lookup` to Program. trace-ir `container_models.rs` describes container operations. | Review matching examples. Store only relevant predicates and result contracts locally. Reject a second overload with different semantics. Leave effect execution out. |
| Flow and build inputs | trace-cxx `cfg_build.rs` requires LowerContext and IR. `compile_commands.rs` handles preprocessing options and command splitting. | Use guarded statement facts first. Only consider flag parsing for explicit read-only imports. Test that compiler wrappers never execute. |

**Cost of local ownership.** Track upstream changes per copied routine. For a new revision run paired fixtures on both sides, explain all deltas, refresh attribution and rerun the standalone suite. An unsupported syntax form remains a coverage gap until proven. No automatic syncing.
