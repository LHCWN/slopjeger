# Dependency graph

[Documentation](../README.md)

## Dependency graph: first-class and practical

The [include graph prototype](../../crates/slopjeger-core/src/dependencies.rs) adapts Pathologist’s traversal and search order. It records one original byte range per include, searches the including directory first for quoted paths and then configured roots, and supports forward dependencies and reverse impact queries. It never searches the host filesystem. Missing, conditional (including header guards), macro-based and unsupported includes mark coverage incomplete. Only resolved literal edges participate in traversal. A path match alone cannot establish that preprocessing executed an include.

At M1b, feed the same graph from the frontend’s parsed trees and active preprocessor events to avoid a second parse. Retain syntax sites for coverage. Key semantic edges by snapshot and effective configuration. At M2, use separate typed relations and only project compatible edges to components. At M3, union reverse impact from both snapshots for deletions and additions. A new header can shadow an existing match without any previous incoming edge. Track failed search probes or rebuild the relevant inventory whenever a change could alter lookup. Incomplete coverage always requires conservative invalidation.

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
