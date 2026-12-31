# Error checks and convention drift

[Documentation](../README.md)

## Required local rule contracts and examples

**errors.lossy-conversion (M1b):** on a recognized expected failure path, returns empty optional or generic status without preserving the typed payload in the return contract.

```cpp
namespace io {
std::expected<Config, LoadError> parseConfig(Path const&);
}

std::optional<Config> loadConfig(Path const& path) {
    auto result = io::parseConfig(path);
    if (!result)
        return std::nullopt;  // Review: failure converted into absence.
    return std::move(*result);
}
```

Report the observable loss in the outward contract, not a proven bug. A documented absence-only adapter is legitimate. Do not prescribe an ABI/signature change. If the actual API needs absence and error, recommend considering a carrier such as expected<optional<T>, E>, given project C++ standard/support.

Select `--only errors.lossy-conversion` or enable the advisory check in [project policy](../configuration.md). The supported binding is a single `auto` local initialized by a resolved qualified call in a global free function. Its next statement tests `!result` or `!result.has_value()` and returns from the failure branch. Recognized outputs are `std::nullopt` or `{}` for `std::optional`, and a literal failure value for an exactly modeled integer or Boolean status. The finding shows the original return, binding, failure guard and selected declaration. Forwarding macros also show their original invocation and replacement list.

An optional overload handles absence and leaves this check quiet. Ambiguous or missing overloads, an unresolved output contract, and intervening statements that could alter the binding produce partial coverage when the check recognizes a candidate. For `!result`, the check considers operator declarations visible at the guard through ordinary and argument-dependent lookup. The `.has_value()` guard tests a Boolean directly. A configured success literal, including one written with a decimal macro, leaves this check quiet. Statement sequences inside functions or lambdas nested in the outer body are outside this check's scope. The [validation report](../validation/M1b.md) shows the different JSON outcomes.

**errors.failure-as-success (M1c):** in a failure branch of a recognized contract, return success with no visible recovery. This includes catch/log/return-success as a single rule with reason subtype, avoiding duplicate warnings.

```cpp
std::expected<void, StoreError> persist(Config const& c) {
    try {
        writeFile(c);
    } catch (const StoreException& e) {
        ::telemetry::log_failure();
        return {};  // Success for std::expected<void, StoreError>.
    }
    return {};
}
```

Report catch and success evidence. If code attempts recovery or status semantics cannot be established, abstain or emit review-only finding. No invented replacement error value. An explicit successful fallback is not automatically swallowed error.

The implemented rule checks direct catches and failure guards in the outer body of a free function. It recognizes an adjacent `auto` binding of a qualified call, negated `std::expected` guards, and simple comparisons against the configured failure or success value of a status result. A success return is `{}` for a resolved `std::expected` or an exact literal for a configured status. A branch may call an explicitly global, parameterless function modeled as logging before its return. An unresolved configured logger yields a coverage issue. The check follows nonthrowing literal statements in execution order and stops at a proven nonthrowing return. For a throw of a supported literal or a braced construction of a resolved empty record, the first compatible handler determines the match. An unresolved throw or handler type in this local shape yields coverage uncertainty. Parser recovery in a `try` leaves its handlers outside definite findings. The finding includes the return and the guard or catch, plus the selected call declaration when applicable. [Configuring status and logging models](../configuration.md)

**errors.mixed-domain-channels (M1c):** an explicit domain failure throw in an API returning expected/status.

```cpp
std::expected<Config, LoadError> read(Path const& p) {
    if (!isSupported(p))
        throw InvalidConfig{};
    if (!exists(p))
        return std::unexpected(LoadError{});
    return Config{};
}
```

Report a direct visible throw alongside an explicit returned error for review only when the thrown type is modeled as a domain failure or supported evidence links it to a comparable domain failure. Otherwise describe the explicit channel without claiming a policy inconsistency. A configured no-domain-exception policy may promote only violations within its established scope. Exclude or downgrade unknown local handler compatibility, infrastructure exceptions, lambdas and explicit exception-enabled boundary contracts. Do not implement transitive escape analysis to force this check.

The implemented advisory rule pairs an intact braced throw of a configured domain exception with an explicit `std::unexpected` construction or a configured literal failure status in the same free function. Lookup handles compatible visible `std::unexpected` declarations and deduction guides, including constructions with an explicit type argument. Each site is a direct statement or the sole statement in an outer `if` branch. A terminating branch or `try` can rule out later sites. A loop with unproven fallthrough ends the local walk. A recognizable literal status return with an unresolved outward contract produces a coverage issue. The rule skips throws inside `try` statements and respects named exception boundaries from project policy. [Configuring domain exceptions and boundaries](../configuration.md)

**errors.ignored-result (M1c):** explicit [[nodiscard]] or modeled fallible result discarded/overwritten in a supported local use. Do not infer fallibility solely from name or status int. Explicit documented discards are eligible suppression. Do not ban valid calls whose effects alone matter.

An explicitly qualified call or an unqualified zero-argument call can supply the selected declaration. A visible `[[nodiscard]]` on a declaration or redeclaration, a resolved `std::expected` return, or an exact status model establishes the contract. The attribute can share a list or appear beside separate lists of known type-neutral attributes. The check covers standalone call expressions and a simple overwrite of a built-in scalar immediately after an `auto` initializer. A by-value `auto` initializer drops top-level `const`. Class assignment may read the old value, including when `std::expected` assigns its payload. Explicit void casts and overwrites that read the original value are valid discards or uses. Macro invocations and replacement lists are recorded separately where available.

**errors.ambiguous-absence (M2 candidate):** an optional-returning API maps both an established not-found case and an established failure to nullopt. Show both paths; no warning from optional alone.

**errors.error-source-erasure (M2 candidate):** a typed error or exception is translated into a generic error without forwarding its code/cause in supported expressions. Document deliberate translation/redaction and avoid flagging unrelated text processing.

**Required valid examples (must remain quiet under the intended rules):**
- `std::expected<std::optional<User>, Error> findUser(UserId);`
- An optional getter for an absent cache entry beside expected-returning mutating methods.
- `bool contains(Key) const` beside a status-returning operation.
- A constructor that throws, noexcept destructor, documented throwing/error-code overload pair.
- A C API adapter that catches C++ exceptions and maps known typed error results to error codes.
- Two independent components with different consistent contracts.
- An explicit migration temporarily allowing both old and new carriers.
- Aliases, templates and unresolved overloads where sufficient semantic evidence is missing.

## Component-level policy and inference

Two modes use the same observations:

**Declared policy:** project owner configures allowed domain carriers for a component, legitimate absence, allowed adapters and exception policy. It is authoritative; a supported definite violation can eventually gate CI. Do not infer that all functions in a component are domain-failure operations. A bool status must be recognized as such before applying carrier policy.

**Observed convention:** derive candidates from repository evidence; report advisory only. Suggested algorithm:

1. Explicit path grouping wins, with optional scope restrictions for namespaces/classes. Without config, start with class scope or directory + namespace and avoid broad directory-wide guesses. Use resolved declaration/definition identity and dependency evidence to validate component boundaries; do not treat graph proximity alone as operation equivalence.
2. Form comparable groups of concrete operations. Use configured operation family or a tightly scoped class/module group with positive contract evidence. Constructors, destructors, predicates, ordinary accessors/absence utilities, test code, public paired overloads and adapters do not vote. Inference must be conservative if role cannot be proven.
3. Deduplicate logical API identities, count observed domain carriers, report multi-carrier and unknown separately. Count a declaration and definition once, not every include or declaration repetition.
4. Measure support and coverage, not just dominance: e.g. six known peer operations and dominant share at least 80% among confidently classified peers, plus at least 60% known among candidate peers. Provisional thresholds, configurable and subject to labeled corpus. Unknown observations do not vote; low coverage or heterogeneous cohorts must abstain or produce summary only.
5. For an outlier, show scope, counts, representative peer source locations, relevant model and possible exceptions. Do not claim certainty about project intent or compare unrelated parts of the repository.
6. Optional `conventions` command generates a reviewable proposal; it never silently updates CI policy. A human may adopt explicit policy or exclude valid families. No centralized training telemetry required.

**Example diagnosis:** "Storage component: 8 of 9 confidently classified peer operations return expected. Newly added updateRecord returns a modeled bool status and an error string. Consider matching existing interfaces or documenting this as an adapter." Include actual peer locations and report unknown coverage. This is advisory until explicitly enforced.

### errors.inconsistent-strategy

The implementation starts with explicitly configured families of named free functions. Resolved `std::expected`, `std::optional` and exact status models supply known carriers. Unmodeled results, unresolved aliases, ambiguous overload groups and bodies with explicit throws count as unknown. Recognizable qualified out-of-line definitions count as unknown while their signatures are outside the lookup subset. Recognizable overload definitions still count toward ambiguity when their signatures cannot be classified. Repeated declarations do not vote. Adapter and test paths are outside the cohort.

The default thresholds require six known peers, at least 80% dominance among known peers and at least 60% known coverage among eligible peers. Each operation is excluded from its own peer counts. The finding includes the observed ratios and up to five peer definitions. `conventions` reports counts even when inference abstains. A partial positional selection or an incomplete semantic scan of a family path prevents outlier inference for that family. Findings are advisory. [Configuration](../configuration.md#project-checks) · [Threshold fixtures](../validation/M2.md)

## History-aware convention drift

`slopjeger check . --diff HEAD --only errors.strategy-drift` applies the configured family thresholds to operations in the base revision. It excludes the evaluated operation from the vote. A new operation with a known outlying carrier can qualify. A changed operation must have previously used the dominant carrier and pair by unique qualified name, canonical parameter types and a matched file. The finding cites representative base definitions and the previous contract when available.

The rule abstains for ambiguous definitions, incomplete families, adapter operations, and migrations in which a majority of the dominant base peers switch to the candidate carrier. If both convention rules surface the same operation and family, the report shows the historical finding and retains both observations in the comparison audit.

This mechanism can later be reused for other *specific* conventions: synchronization primitive or mutex ownership model, logging abstraction, ownership conventions, project-specific result wrappers. Do not implement general statistical style inference for all code at once; each family needs its own role and exception model.
