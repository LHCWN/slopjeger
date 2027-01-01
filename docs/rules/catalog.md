# C++ rule catalog

[Documentation](../README.md)

Rule IDs identify the purpose of each check. Profiles select which checks run. `default` is the built-in profile for general use. Architecture checks describe dependencies and component boundaries. Security checks cover security-specific contracts and use the planned opt-in `security` profile. [Architecture checks](graph-checks.md) · [Security plan](../plans/shared-rules-and-security.md#m6--security-checks)

Priority P0 is the release foundation, P1 is a candidate after the foundation and P2 is backlog. S, L, P, G and D indicate syntax, local, project index, dependency graph and diff evidence. Rules with uncertain semantics stay advisory.

## Correctness

| ID | Priority / facts | Behavior and limits |
| --- | --- | --- |
| bug.branch-clone | P0/S | Same explicit if/else bodies; compare supported syntax preserving identifiers/literals. Removing condition could remove side effects. No autofix. |
| bug.empty-catch | P0/S | Empty catch body, excluding documented intentional handling and modeled cases; not every empty handler is wrong. |
| bug.chained-comparison | P0/S | Expressions e.g. a < b < c. Unknown overloaded operators/DSL make review-only. Distinguish template grammar. |
| bug.assignment-in-condition | P1/S | Unparenthesized assignment condition; allow explicit idioms and distinguish declaration conditions. |
| bug.self-assignment | P1/L | Same binding with established builtin assignment; overloaded behavior or volatile excludes. |
| bug.move-then-access | P2/L | Requires modeled consumption, subsequent sensitive access and no reinitialization. std::move alone does not imply a move; moved-from objects are not generically invalid. |
| bug.dangling-view | P2/L | Obvious explicit string_view from supported temporary string expression. Do not claim broad lifetime analysis. |
| bug.invalidated-iterator | Opt-in/L | [Uses of invalidated standard-container iterators](iterator-invalidation.md). Advisory. |
| bug.overwritten-initialization | P1/L | Builtin local overwritten before read on a supported path; skip side effects, volatile, escapes and unknown flows. |
| bug.ignored-input | P1/L | Named unused parameter in added concrete non-override implementation; exclude [[maybe_unused]], callbacks, ABI signatures and macro uncertainty. Advisory. |
| bug.noop-validation | P2/L | Known validation contract and no input-dependent behavior, not just function name. |
| bug.ignored-config | P2/P/G | Recognized parsed field with no observed reads in a closed or known component, using resolved symbol references. Unknown reference targets and indirect access are not proof. |

## Error handling and result contracts

| ID | Priority / facts | Behavior and limits |
| --- | --- | --- |
| errors.placeholder-success | P0/S/L | [Explicit stub marker and unconditional success](placeholder-success.md). |
| errors.lossy-conversion | P0/L | [error checks and convention drift](error-checks.md), observational diagnostic. |
| errors.failure-as-success | P0/L | [error checks and convention drift](error-checks.md), only supported explicit failure paths. |
| errors.mixed-domain-channels | P0/L | [error checks and convention drift](error-checks.md), initially advisory. |
| errors.ignored-result | P0/L | [error checks and convention drift](error-checks.md), known API/annotation/model. |
| errors.inconsistent-strategy | P1/P | Component-level policy/inference ([error checks and convention drift](error-checks.md)), advisory unless explicit supported policy. |
| errors.strategy-drift | P1/P/D | [A changed or added carrier that differs from the base cohort](error-checks.md#history-aware-convention-drift). |

## Simplification and modernization

| ID | Priority / facts | Behavior and limits |
| --- | --- | --- |
| simplify.redundant-return | P0/S | Trailing bare return in an explicit ordinary void function. Requires continuous original source from the return to the closing brace. |
| simplify.boolean-return | P1/L | if/else returning true and false; replacement requires known conversion validity and unchanged behavior. |
| simplify.repeated-access-section | P1/S | Semantically redundant adjacent access labels; preserve comments/conditional contexts. |
| simplify.redundant-guard | P1/L | Narrowly supported standard-container empty guard before iteration or redundant known local condition; require unchanged control behavior. |
| modernize.nullptr | P1/L | Literal 0/NULL in established pointer initialization, configured standard supports nullptr; avoid overload-sensitive replacements. |
| modernize.defaulted-special-member | P2/L | Empty special members; defaulting can change semantics, triviality and initialization. Review only. |
| modernize.prefer-emplace | P2/L | Very narrow explicit standard container cases; emplace is not universally equivalent or preferable. |
| modernize.make-smart-pointer / override / c-style-cast | P2/L/P | Use validated reused type/overload/member lookup where it establishes applicable cases; construction, access and overload subtleties still limit rewriting. Delegate to clang-tidy when appropriate. |
| simplify.redundant-null-check | P1/L | Same local after direct recognized std::make_unique; skip reassignments, unknown aliases, custom types/macro and ownership changes. |

## Design and duplication

| ID | Priority / facts | Behavior and limits |
| --- | --- | --- |
| design.identity-helper | P1/L | Function returns its input unchanged; exclude forwarding/conversion hooks, extension points and externally visible stable APIs. |
| design.trivial-forwarder | P1/L/P | Single direct call forwarding parameters, no other visible behavior. A facade, adapter, ABI boundary or customization point is valid. |
| design.duplicate-body | P1/P | Exact normalized structural clones above minimum size, verified on collision. See [structural comparison and false completeness](clones.md). |
| design.duplicate-new-helper | P1/P/D | [New helper with a verified matching body in the base revision](clones.md#designduplicate-new-helper). |
| design.unused-private-helper | P1/P/G | Candidate from resolved symbol-reference/dependency graph only under sufficient visible scope; exclude registration, callbacks, uncertain templates/macros/indirect references. Advisory unless scope is established closed. |
| design.redundant-factory / single-implementation-interface / single-purpose-template | P2/P | Architecture reviews only, explicitly exclude extension, ABI, injection, test-double and external use cases. |

## Tests

| ID | Priority / facts | Behavior and limits |
| --- | --- | --- |
| tests.trivial-assertion | P0/S | Recognized test assertion with literal true or tautological constant comparison. No claim about test coverage from one assertion. |
| tests.self-comparison | P1/L | Recognized assertion compares same stable builtin binding; exclude NaN-sensitive values and custom equality. |
| tests.no-known-assertion | P1/L | Review test with no visible assertion or modeled verifier. Exclude valid smoke/no-crash tests and unresolved helper/framework calls. |
| tests.assertion-regression | P1/D | [A literal true replacement or pure removal of modeled assertions from a matched GoogleTest](../architecture/changes.md#test-and-suppression-review). |
| tests.exception-swallowed / sleep-based-sync | P2/L | Narrow framework patterns with safeguards, no universal test-style gate. |

## Review policy

| ID | Priority / facts | Behavior and limits |
| --- | --- | --- |
| review.new-suppression | P1/D | [An added or retargeted inline suppression in a Git comparison](../architecture/changes.md#test-and-suppression-review). |

Compare applicable checks with equivalent clang-tidy rules using explicit supported cases. Record narrower applicability and evidence in the comparison results. [Comparator plan](../validation/comparison.md)

See the [graph checks](graph-checks.md), [architecture candidates](architecture.md) and [code review candidates](review-checks.md). The [milestones](../plans/roadmap.md) determine pilot scope.
