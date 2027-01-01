# Dependency graph

[Documentation](../README.md)

## M2 snapshot index

The [project index](../../crates/slopjeger-core/src/project.rs) freezes supported free-function declarations from complete preprocessing contexts. It keeps a separate translation-unit identity for internal linkage. A selected declaration links to a definition when the definition sees that declaration in its own context, both signatures agree and a unique compatible definition is present. An external definition may link across entries when its declaration and body boundaries are outside conditional blocks in its own file. Ordinary header guards and conditions inside the body allow that link. The edge still records the original selection. A same-spelling definition in an independent file supplies no link.

The graph uses active literal include events, selected direct calls, address-of uses of qualified functions such as `&api::run` and `&::api::run`, and resolved record types in function signatures. Each edge carries its original source location and observed entry contexts. When a forwarding macro supplies a use, the graph preserves its invocation and replacement as separate locations. Candidate and unresolved edges are available for review and excluded from policy projection. Header content contributes edges observed in each entry.

When preprocessing recovers from missing or unsupported dependency input, the index keeps the entry's original declaration spellings and unresolved call observations. A literal include with a resolved path stays verified when its directive is confirmed active in that translation unit. This applies to nested includes and includes inside a branch whose condition is known to hold. The recovered declarations stay outside cross-entry symbol resolution. Body comparisons can use recovered syntax for advisory findings when their normalized evidence is available.

A cycle witness comes from one observed translation unit or from independently analyzed entry edges with no conditional-arm or macro provenance. Its ordered edges form a closed path through configured components. Strongly connected components yield one deterministic witness per projection and context. Project inference uses the current snapshot and configured preprocessing inputs. [M2 validation](../validation/M2.md)

## Dependency graph: first-class and practical

The [include graph prototype](../../crates/slopjeger-core/src/dependencies.rs) adapts Pathologist’s traversal and search order. It records one original byte range per include, searches the including directory first for quoted paths and then configured roots, and supports forward dependencies and reverse impact queries. It never searches the host filesystem. Missing, conditional (including header guards), macro-based and unsupported includes mark coverage incomplete. Only resolved literal edges participate in traversal. A path match alone cannot establish that preprocessing executed an include.

The active project graph uses preprocessor events and the semantic tree from the same scan. At M3, union reverse impact from both snapshots for deletions and additions. A new header can shadow an existing match without any previous incoming edge. Track failed search probes or rebuild the relevant inventory whenever a change could alter lookup. Incomplete coverage always requires conservative invalidation.

Required graph layers

```text
File/include graph: source or header -> included header
Symbol graph: referencing symbol -> referenced declaration/definition
Direct-call edges: call site -> selected or candidate callee(s)
Type dependency edges: derived -> base; declaration/type use -> dependency
Component projection: source component -> dependency component
```

Store edges only as required by enabled checks. Each edge has an evidence source span, relation kind, resolution status (known under observed context / candidate / unresolved), relevant preprocessor context and origin. Preserve distinct declaration/definition/overload identities, internal linkage and qualified names. A reference is not necessarily a call, an include is not necessarily a usage, and a possible edge is not a definite one. Virtual/indirect calls may have known candidates but completeness must not be assumed.

Graph operations are ordinary bounded adjacency/reverse-adjacency queries, SCCs, and graph traversal from explicit entry/test roots. Use an explicit component mapping (paths or namespaces where reliably established); project the graph per selected relation/policy rather than mixing unrelated edge kinds. Report concrete edge/cycle witnesses, not generic coupling scores.

Flagship uses:
- new component cycle or newly introduced edge violating a declared layer policy;
- a new direct dependency that bypasses an explicitly required project adapter;
- an added function with no observed production references, or only test-side observed callers, as advisory unless a deliberately closed scope and reliable reference coverage justify stronger language;
- candidate unnecessary wrapper or direct duplicate with existing callable peer, using actual known references/overload identities;
- prioritize impacted components for future invalidation: reverse includes and relevant symbol/candidate dependencies, not unrestricted whole-program analysis.

Avoid graph-wide reachability claims. Entry sets, linkage, callbacks, macros, registration, public ABI, unknown calls and unexamined configurations limit negative evidence. Cycles using mutually exclusive contexts are uncertain, not confirmed. Explicitly configurable allowed/cyclic components and legitimate boundaries prevent false positives. Use hash/indexed structures, deterministic iteration and SCC traversal proportional to vertices plus edges; do not compute all-pairs reachability.
