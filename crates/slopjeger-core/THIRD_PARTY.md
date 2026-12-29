# Pathologist source in slopjeger-core

Copied from [Pathologist at 306f0cb4e991e49a17d4a0d3f30e7cff5dfb7325](https://github.com/LHCWN/pathologist/tree/306f0cb4e991e49a17d4a0d3f30e7cff5dfb7325). Copyright (c) 2024 trace contributors. Preserve the [MIT notice](LICENSE-Pathologist) with distributions.

| Original file | Local file | Selected code and changes |
| --- | --- | --- |
| `crates/trace-cxx/src/parse.rs` | `src/frontend/mod.rs` | Thread-local C++ parser, language initialization and reset. Parse original bytes. Omit C mode, syntax rewriting, lowering and previous-tree reuse. |
| `crates/trace-preproc/src/line_map.rs` | `src/frontend/line_map.rs` | Token origin records, interning, insertion, predecessor lookup and origin access. Use standard HashMap, private tables and u32 insertion offsets. Validate offset order and table indices. Omit serialization, signature hashing and map editing. |
| `crates/trace-cxx/src/deps.rs` | `src/dependencies.rs` | Adapted `reachable_paths` and local-first search from `resolve_include`. Use Tree-sitter include nodes, snapshot membership and ordered roots. The graph checks its inventory and targeted preprocessing probes only candidate paths through the supplied snapshot. Preserve sites and add reverse traversal. Omit unrestricted host searches, partition logic and basename guesses. |
| `crates/trace-preproc/src/lexer.rs` | `src/frontend/preprocess/lexer.rs` | Adapted logical-character lookahead, line splicing, literal prefixes, raw-string delimiter scanning and comment skipping. Keep physical byte ranges and stop on unsupported lexical forms. |
| `crates/trace-preproc/src/conditionals.rs` | `src/frontend/preprocess.rs` | Adapted conditional arm outcomes. Record source byte ranges and the consulted macro's provenance for the supported condition subset. The local rule uses original bytes retained per translation unit for reporting. |
| `crates/trace-ir/src/symbol.rs` | `examples/semantic/mod.rs` | Adapted `Function::takes_argument_count` to a single argument and nonvariadic declarations. Count trailing default arguments from syntax. No IR dependency. |
| `crates/trace-ir/src/symbol.rs` | `src/frontend/lookup.rs` | Adapted `Function::takes_argument_count` for direct calls with a fixed parameter list. Read parameters from the preprocessed tree and combine defaults across visible redeclarations before checking arity. The selected overload also retains original declaration and attribute evidence for the local rules. |

Run `cargo test --locked -p slopjeger-core --test frontend --test dependencies`. Run `cargo test --locked --example semantic_probe` for the separate experiment. The line map probe supplies synthetic records. Run `cargo test --locked -p slopjeger-core --test preprocess --test lookup` for exact byte mappings and overload evidence from the bounded preprocessing path. Broader preprocessing and upstream parity remain open. Review changes manually when updating the source revision.
