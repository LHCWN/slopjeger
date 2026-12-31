# Graph and policy checks

[Documentation](../README.md)

## architecture.forbidden-dependency

An observed include or resolved symbol dependency violates a configured directional policy. The finding identifies the source range, relation kind, component direction and dependency target. Calls and function references cite the selected declaration and any verified definition. Policy can forbid a direct call while allowing an include to the same component. Paths declared as adapters are outside the projection.

Enable the rule with `slopjeger check . --only architecture.forbidden-dependency`. The report also includes concrete cycle witnesses for `architecture.cycle_kinds`. Candidate edges and paths with ambiguous component ownership receive coverage issues. A positional scan only emits primary findings in selected files. [Configuration](../configuration.md#project-checks) · [Project evidence](../validation/M2.md)

## architecture.new-component-cycle

`slopjeger check . --diff HEAD --only architecture.new-component-cycle` looks for a new directed component pair whose endpoints were outside a shared strongly connected component in every observed base projection. The finding starts with the new edge and walks back to it through verified source edges. It uses the configured `cycle_kinds` and adapters. The full project is needed to establish the base graph. A changed route inside an existing cyclic component group stays out of the history findings. Edges from incompatible translation-unit contexts cannot close a cycle together. [Project history replay](../validation/M3.md#project-history-replay)

## Dependency-graph and semantic-policy checks

| ID | Stage / facts | Rule / legitimate exceptions |
| --- | --- | --- |
| architecture.forbidden-dependency | P1/G | Concrete include or resolved symbol/call edge violates a declared directional layer/component policy. Report source edge, target and policy. Candidate-only edges advisory. |
| architecture.new-component-cycle | P1/G/D | New SCC or newly cyclic edge in selected component projection relative to base. Report an actual cycle witness; exclude configured allowed cycle scope and incompatible preprocessing contexts. |
| architecture.adapter-bypass | P1/G | New direct dependency on lower-level modeled API where a specified boundary forbids that edge. Legitimate adapter implementations/tests allowed explicitly. |
| design.only-test-references | P1/G | Added internal function or small helper group has observed test references but no observed production references; report as review with scope and unresolved coverage, never assert global dead code. |
| design.unwired-helper | P2/G | Added helper with no observed incoming symbol references in a sufficiently known component; account for registration, external linkage, entry roots and unknown calls. |
| design.forwarding-chain | P2/P/G | Several recognized trivial forwarding functions along resolved direct calls without new visible behavior; report chain, allow intentional architecture/API boundary. |
| errors.contract-through-wrapper | P2/L/G | Known error carrier changes over a short chain of explicitly recognized forwarding/adapting functions; report actual chain and conversion, not generalized interprocedural error propagation. |

For P1, favor explicit policy violations and new cycles over speculative reachability. Compute SCCs only for configured relation projections and retain original source edge witnesses. These checks exploit our reusable dependency and lookup facilities without pointer analysis.

Also evaluate `errors.ambiguous-absence`, `errors.error-source-erasure`, `errors.string-matched-error` and `errors.unchecked-result-access` after M1. The last two are potentially noisy; they require known contracts and explicit type/flow evidence.

### Concrete additional example: unnecessary parallel implementation

```cpp
// Existing internal helper:
std::string makeKey(int tenant, int object) {
    return std::to_string(tenant) + ":" + std::to_string(object);
}

// Newly introduced:
std::string buildCacheKey(int owner, int id) {
    return std::to_string(owner) + ":" + std::to_string(id);
}
```

A small clone like this may be legitimate and fall below a configurable minimum-size threshold. For a sufficiently substantial matching body, show both definitions and suggest reviewing reuse, not mechanically replacing calls. Different visibility, types, contract, future evolution, overloads and literal differences can justify separate code.
