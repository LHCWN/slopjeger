# Source handling and local facts

[Documentation](../README.md)

## Source, preprocessing and parser contract

- Keep original source bytes and authoritative byte ranges; define display line/column encoding and support invalid UTF-8 without panic. Respect ignore/exclusion policies and configured source extensions; do not follow directory symlinks by default. C-compatible headers are expected; full C rule support is not mandatory.
- Copy the required portions of Pathologist's custom preprocessor as a best-effort improvement over raw CST whenever semantic rules need declarations/macros/includes. A bare source checkout must still be analyzable. Support optional user-provided include roots and defines; if a compilation database happens to exist, optional read-only consumption of selected flags may improve precision, but it is neither needed nor generated. Do not invoke a compiler or build by default.
- Maintain an explicit preprocessing context and provenance: original spelling span, expansion/invocation span, include origin, selected conditional branch, and whether a macro/define/include was configured, inferred, unresolved or skipped. Use capability actually available in the reused component; extend only necessary mappings.
- A raw branch can be inspected syntactically even if not selected by preprocessing. Semantic conclusions are scoped to the analyzed configuration(s). Never merge mutually exclusive definitions or edges into a definitely coexisting set. No exhaustive macro-configuration enumeration. Set budgets for preprocessing depth, macro expansion, repeated contexts, large/system headers; missing includes and resource limits produce coverage diagnostics rather than invalid certainty.
- Share context-appropriate header/index work where existing reuse allows, avoiding duplicate full-header analysis per TU. Deduplicate findings seen in several expansions/TUs by original source anchor and sufficient context, retaining configuration-specific findings where behavior differs.
- Normalize compiler-specific syntax using existing parser adaptation and accurate source maps. Use one Parser per worker; compile Tree-sitter queries for candidate discovery, not semantic conclusions. Keep Trees only while needed. Do not discard a good region because another unrelated region fails.
- Source locations reported to users must point to editable original files, never solely to synthetic preprocessed text. Macro-generated diagnostic evidence must distinguish spelling and invocation; disable unsafe fixes. Unresolved macros, parser errors, missing declarations and conflicting configurations cause targeted abstention or advisory findings, not entire-project failure.

## Symbols and local facts — no specialized IR

Expose the supported existing declaration/type/overload lookup through a lightweight interface. Its scope directly reflects the rules; do not reproduce full C++ semantics. Reuse lexical lookup, local bindings, namespaces/classes, type aliases, basic template handling, receiver/ref/cv qualification, argument typing and overload candidate ranking wherever validated. Keep resolution as evidence, not proof of complete compiler-equivalent semantics.

```text
SymbolId + source origin + owning scope and declaration identity
DeclaredType / recovered TypeFact + provenance + uncertainty

Resolution =
  Selected(candidate, evidence, uncertainty)
  | Candidates(ids, evidence, uncertainty)
  | Unresolved(reason)

FunctionSummary
  symbol_id, declaration/definition/body ranges, signature/type information
  scope, known attributes/roles, configuration provenance
  required local binding/return/throw/call observations
  optional rule-specific summaries (failure mappings, clone hash)

Local facts (only for enabled rules)
  binding uses/writes, simple guards and branches, selected calls
  escape/unknown-side-effect barriers and parse/config uncertainty
```

Use the reused AST/CST and focused owned records indexed by symbols/source positions. These are **not a lowered instruction IR**; do not introduce an instruction set, general memory locations, transfer-function language, generic fact database or PAG. Do not preserve raw Tree-sitter Node handles beyond the owning tree lifetime. Do not resolve names merely by searching globally for the same bare spelling.

Direct-call lookup builds a namespace declaration index on demand for each preprocessed translation unit. The index retains source order across reopened namespaces and applies declaration and coverage cutoffs at the lookup position. Stored tree ranges refer to the translation unit's parsed text. Selected calls still carry the original snapshot origins.

Use candidate sets conservatively: when all feasible known candidates have the same contract and relevant coverage is sufficient, a rule may reason about that shared contract; when they disagree or unknown candidates cannot be excluded, downgrade/abstain. Distinguish static selected overload, possible virtual target, unresolved indirect call and unsupported template. No pointer analysis to recover unknown targets.

For local reasoning reuse existing scope/statement/CFG facilities if separable, or implement a small direct CFG over CST statements only when a rule needs it. Handle ordinary branches, early returns and modeled effects; unsupported constructs are explicit barriers. Narrow per-function summaries can be consulted via resolved direct dependencies (e.g. known error-contract propagation through a forwarding helper), with cycle guards and bounded depth. No general interprocedural fixpoint, context-sensitive memory/alias analysis, or generalized exception solver.
