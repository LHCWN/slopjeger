# Architecture proposals

[Documentation](../README.md) · [Existing graph checks](graph-checks.md) · [Experiments](../plans/experiments.md)

These are advisory candidates. Use configured components, declared public surfaces, permitted dependency directions and the [typed graph](../architecture/graph.md). Directory names alone cannot prove ownership. Record the smallest actionable source witness, its configuration and the policy that made it interesting.

## Boundary violations

| Candidate | Positive fixture and evidence | Legitimate control or abstention |
| --- | --- | --- |
| `architecture.private-type-leak` | A public signature exposes another component’s internal type through a resolved alias. Show signature → alias → type declaration and both owners. | Public opaque handle, documented export, dependent alias or unknown visibility. |
| `architecture.private-header-import` | A consumer outside the owning component includes a header explicitly classified private. Show the include token and resolved header. | Same component, friend target, approved test seam or unresolved shadowed header. |
| `architecture.production-test-dependency` | A production entry gains a path to a test-only library. Show the first edge into test code and the shortest path from the entry. | Shared support library, test build only or unverified conditional branch. |
| `architecture.transitive-boundary` | An explicit policy prohibits reaching storage from UI except through a gateway. A new UI → helper → storage path avoids every permitted gateway. | Every witnessed path crosses a gateway, or edges belong to incompatible configurations. |
| `architecture.foreign-state-write` | A non-owner writes a resolved member designated owner-only. Show the assignment and field policy. | Initialization by an approved builder, local copy, unresolved alias or overloaded assignment. |
| `architecture.composition-root-escape` | A service directly constructs a configured concrete backend outside permitted wiring sites. Show constructor, owning component and policy. | Factory implementation, value object, authorized integration test or ambiguous construction. |

## Architecture drift across revisions

| Candidate | Positive fixture and evidence | Legitimate control or abstention |
| --- | --- | --- |
| `architecture.public-include-expansion` | Adding one public include exposes a previously internal dependency to multiple consumer components. Show the new route and count affected consumers. | Planned re-export, unchanged closure after a move or missing base graph. |
| `architecture.fanout-budget` | A component crosses an explicit distinct external-owner budget. Report the prior count, new owners and first site per owner. | Repeated calls to one owner, already over budget without growth or unstable mapping. |
| `architecture.new-mutual-api` | Two exported interfaces now name each other’s types. Show both signature sites even when forward declarations avoid an include cycle. | Private implementation references, approved paired protocol or aliases with unknown targets. |
| `architecture.policy-fork` | Two components now implement conflicting variants of a configured canonical mapping for the same enum keys. Show the first mismatched key and both constants. | Platform-specific mappings, different domain keys or computed values. |
| `architecture.cross-layer-orchestration` | A function newly coordinates calls to a configured forbidden combination of owners, even though each single edge is permitted. Show both calls and the combination policy. | Composition root, distinct functions or mutually exclusive paths with no joint execution evidence. |
| `architecture.duplicate-registration` | Two active registration calls bind the same literal key in the same known registry under a uniqueness contract. Show both sites. | Multimap, explicit replacement, separate registries or unknown startup contexts. |

## Query and reporting contract

For the gateway check, remove authorized gateway vertices from the configured projection and run a bounded breadth-first search from the prohibited source. Return one shortest surviving path with stable tie breaking. Validate the actual source edges along that path. A projected component path alone cannot prove an executable call sequence. On budget exhaustion report incomplete analysis.

For a new cycle, compare edge membership inside strongly connected components on both sides. A new edge within an existing cycle can create a new witness even if the vertex set is unchanged. For a changed edge A → B, reconstruct B → A in the current projection. Keep a compatible configuration across the entire witness.

Group a specialized violation with a generic forbidden edge at the same site. Keep one primary diagnosis with related rule IDs. A public type leak and a separate forbidden include may require independent edits. Preserve both when the fixes differ.
