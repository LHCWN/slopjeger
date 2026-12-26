# Error channels and local flow

[Documentation](../README.md)

## Why this is more than another error-style rule

The same domain operation may have inconsistent failure contracts across a component:

```cpp
std::expected<Record, StoreError> loadRecord(Key key);
std::expected<void, StoreError> storeRecord(Record const& r);
std::expected<void, StoreError> eraseRecord(Key key);

// New agent-added API for the same component:
bool updateRecord(Record const& r, std::string& err);
```

Even with individually correct implementations, callers now need two conventions, and typed errors may be reduced to a boolean/string. But the mere use of different mechanisms is not a defect: optional can denote successful absence; an ABI boundary may intentionally translate failure to codes; a function may throw for infrastructure failures and return expected for recoverable domain failures.

Distinguish:

- **Local failure propagation:** how failure is detected and mapped, whether success can be reported despite a failure, and whether error provenance is discarded.
- **Interface consistency:** which carrier is exposed for comparable operations in a logical component.
- **Historical drift:** an added/changed operation deviates from an established base-revision contract.
- **Explicit boundary conversion:** may legitimately transform an error carrier, ideally retaining necessary error information and not returning success upon failure.

No universal rule "all code should use exceptions" or "all code should use expected." C++ Core Guidelines E.1 inspires deliberate consistency; it does not imply one style throughout all modules.

## Model error channels with role and provenance

A function can expose multiple channels. Record observations separately, not one enum per function.

```text
ContractFact {
  function_id, range,
  channel: Expected | Optional | ExplicitThrow | ErrorCode |
           Status | BoolStatus | OutParameter | Sentinel | Unknown,
  role: DomainFailure | Absence | Predicate | Boundary | Unknown,
  provenance: ExplicitType | ExplicitSyntax | ConfigModel |
              ResolvedDeclaration | LocalPattern,
  type_spelling, optional_error_payload, success_convention,
  evidence_ranges, uncertainty
}
```

Initial recognizers:
- Explicit `std::expected<T, E>`: typed domain carrier. `std::unexpected`, .has_value(), bool guard and .error() only in supported recognized contexts.
- Explicit `std::optional<T>`: presence carrier, **not automatically an error contract**. Distinguish absence from error only when there is positive evidence, e.g. a known failure path mapped to nullopt. `expected<optional<T>, E>` is deliberate separation of failure and absence. `expected<T, error_code>` is one carrier with payload, not two interfaces.
- Explicit `std::error_code` / recognized status type or modeled status API. `std::error_code` explicit boolean conversion tests for a nonzero value, unlike expected/optional truth; do not unify success predicates. For generic int/bool/enum, require documented configured convention or strong supported local evidence. Names like isReady/find/load alone are not evidence of error semantics.
- Explicit throw/rethrow in the relevant body; track local try-handler context. No visible throw is not proof of no exceptions. Throw inside a nested lambda is not automatically a throw of the enclosing function. Constructor and destructor behavior is not a peer API return strategy. .value() may throw on missing values; distinguish it from unchecked dereference and deliberately thrown domain error.
- Custom library types must be modeled explicitly, e.g. `llvm::Expected<T>`, `llvm::Error`, `absl::StatusOr<T>`, project Result or status types. Do not assume identical success semantics across them. Add only models with tested accessors and conditions.
- Out-parameters are not intrinsically error channels. Recognize configured signatures or supported explicit error sinks only.
- Use the reused type and alias resolver, including its supported member/overload/auto deduction cases. Unresolved dependent aliases and ambiguous candidate contracts remain unknown. An unknown auto return is unknown rather than inferred infallible.

## Minimal local error-flow analysis

Implement bounded, demand-driven recognizers for common patterns, not full data-flow or a symbolic executor:

1. Recognize a result variable initialized by an explicitly modeled or safely resolved fallible API (including supported qualified/member overloads); use the selected overload and its return/parameter model. Record contract, resolution provenance and preprocessing context.
2. Recognize a branch predicate tied to the same lexical binding (e.g. `!r`, `r.has_value()`, a modeled status compared to a literal). Do not infer equivalent overloaded predicates on unknown types.
3. Within a supported branch, associate returns/throws and visible error extraction with failure/success observation. Unknown writes, escaping aliases, reassignments, unsupported nested flow or unknown transformations break the proof.
4. Classify observable mapping: preserve/translate typed error, map to generic status, return absence, return success-like value, explicitly throw, or unknown.
5. Include exact evidence spans and legitimate exceptions. Do not infer recovery from logging alone, but abstain or mark review when recovery or a documented conversion is possible. An unrecognized helper consuming the error may matter.

Small internal fact:

```text
ErrorMapping {
  input_contract, input_binding, failure_guard, error_read_sites,
  output_contract, output_action, output_range,
  potentially_recovered: yes | no_evidence | unknown,
  evidence, barriers
}
```

"no_evidence" is not proof absence of recovery. Only report clear local patterns as high-confidence; noisy recovery heuristics stay experimental. If the failure contract passes through a trivial forwarding helper, a narrowly scoped summary or the resolved declaration/model is enough. Do not lower statements to a specialized IR, build a PAG, or use a general propagation solver; unknown indirect calls and arbitrary aliasing are out of scope.

Mandatory overload/model fixture: two project APIs with the same qualified name, e.g. `io::open(const char*) -> int` (modeled status, zero success) and `io::open(Path const&) -> std::expected<File, Error>` (expected-like). Given a known Path argument, the linter must apply the second contract; given a const char* argument it must apply the first. If argument inference cannot separate the overloads, do not choose one by spelling. Also test a same-named method in another namespace, default parameters, and a macro-expanded call whose original invocation span can be reported. No compiler is needed at lint runtime.
