# C++ and structural rule catalog

[Documentation](../README.md)

All listed names are proposed internal stable IDs once implemented. Priority P0 = release foundation; P1 = candidate after foundation; P2 = backlog. S/L/P/G/D mean syntax/local/project-index/dependency-graph/diff facts. Rules with uncertain semantics stay advisory. Require a documented guardrail, not just a Tree-sitter query.

## Foundational and C++ checks

| ID | Stage / facts | Initial behavior and limitations |
| --- | --- | --- |
| bug.branch-clone | P0/S | Same explicit if/else bodies; compare supported syntax preserving identifiers/literals. Removing condition could remove side effects. No autofix. |
| bug.empty-catch | P0/S | Empty catch body, excluding documented intentional handling and modeled cases; not every empty handler is wrong. |
| bug.chained-comparison | P0/S | Expressions e.g. a < b < c. Unknown overloaded operators/DSL make review-only. Distinguish template grammar. |
| simplify.redundant-return | P0/S | Trailing bare return in explicit ordinary void function; no macro ambiguity. |
| simplify.boolean-return | P1/L | if/else returning true and false; replacement requires known conversion validity and unchanged behavior. |
| bug.assignment-in-condition | P1/S | Unparenthesized assignment condition; allow explicit idioms and distinguish declaration conditions. |
| bug.self-assignment | P1/L | Same binding with established builtin assignment; overloaded behavior or volatile excludes. |
| simplify.repeated-access-section | P1/S | Semantically redundant adjacent access labels; preserve comments/conditional contexts. |
| simplify.redundant-guard | P1/L | Narrowly supported standard-container empty guard before iteration or redundant known local condition; require unchanged control behavior. |
| modernize.nullptr | P1/L | Literal 0/NULL in established pointer initialization, configured standard supports nullptr; avoid overload-sensitive replacements. |
| modernize.defaulted-special-member | P2/L | Empty special members; defaulting can change semantics, triviality and initialization. Review only. |
| modernize.prefer-emplace | P2/L | Very narrow explicit standard container cases; emplace is not universally equivalent or preferable. |
| bug.move-then-access | P2/L | Requires modeled consumption, subsequent sensitive access and no reinitialization. std::move alone does not imply a move; moved-from objects are not generically invalid. |
| bug.dangling-view | P2/L | Obvious explicit string_view from supported temporary string expression. Do not claim broad lifetime analysis. |
| modernize.make-smart-pointer / override / c-style-cast | P2/L/P | Use validated reused type/overload/member lookup where it establishes applicable cases; construction, access and overload subtleties still limit rewriting. Delegate to clang-tidy when appropriate. |

These checks are candidate complements to `bugprone-branch-clone`, `bugprone-empty-catch`, `bugprone-chained-comparison`, `readability-redundant-control-flow`, `readability-simplify-boolean-expr`, `modernize-use-nullptr` and other existing checks. Read upstream exact behavior. Port only meaningful cases. Do not present a narrower source matcher under an upstream check name as if equivalent.

## Anti-slop and structural checks

| ID | Stage / facts | Rule / legitimate exceptions |
| --- | --- | --- |
| slop.placeholder-success | P0/S/L | Explicit TODO/stub/not-implemented marker in a body together with recognized unconditional success/constant result. Exclude examples, mocks, deliberate no-op and unsupported contracts. |
| tests.trivial-assertion | P0/S | Recognized test assertion with literal true or tautological constant comparison. No claim about test coverage from one assertion. |
| errors.lossy-conversion | P0/L | [error checks and convention drift](error-checks.md), observational diagnostic. |
| errors.failure-as-success | P0/L | [error checks and convention drift](error-checks.md), only supported explicit failure paths. |
| errors.mixed-domain-channels | P0/L | [error checks and convention drift](error-checks.md), initially advisory. |
| errors.ignored-result | P0/L | [error checks and convention drift](error-checks.md), known API/annotation/model. |
| slop.identity-helper | P1/L | Function returns its input unchanged; exclude forwarding/conversion hooks, extension points and externally visible stable APIs. |
| design.trivial-forwarder | P1/L/P | Single direct call forwarding parameters, no other visible behavior. A facade, adapter, ABI boundary or customization point is valid. |
| slop.redundant-null-check | P1/L | Same local after direct recognized std::make_unique; skip reassignments, unknown aliases, custom types/macro and ownership changes. |
| slop.overwritten-initialization | P1/L | Builtin local overwritten before read on a supported path; skip side effects, volatile, escapes and unknown flows. |
| slop.ignored-input | P1/L | Named unused parameter in added concrete non-override implementation; exclude [[maybe_unused]], callbacks, ABI signatures and macro uncertainty. Advisory. |
| tests.self-comparison | P1/L | Recognized assertion compares same stable builtin binding; exclude NaN-sensitive values and custom equality. |
| tests.no-known-assertion | P1/L | Review test with no visible assertion or modeled verifier. Exclude valid smoke/no-crash tests and unresolved helper/framework calls. |
| slop.duplicate-body | P1/P | Exact normalized structural clones above minimum size, verified on collision. See [structural comparison and false completeness](clones.md). |
| slop.duplicate-new-helper | P1/P/D | Newly introduced helper duplicates pre-existing implementation; attach actual original code location. |
| errors.inconsistent-strategy | P1/P | Component-level policy/inference ([error checks and convention drift](error-checks.md)), advisory unless explicit supported policy. |
| errors.strategy-drift | P1/P/D | Historical contract drift ([error checks and convention drift](error-checks.md)). |
| tests.assertion-regression | P1/D | New literal true replaces a nontrivial assertion or all modeled assertions removed from matched test; review, not proof of incorrect change. |
| review.new-suppression | P1/D | Newly added in-source lint suppression or weakening of own configured gate; report evidence and ask for rationale. No blanket prohibition. |
| slop.noop-validation | P2/L | Known validation contract and no input-dependent behavior, not just function name. |
| slop.ignored-config | P2/P/G | Recognized parsed field with no observed reads in a closed or known component, using resolved symbol references. Unknown reference targets and indirect access are not proof. |
| slop.unused-private-helper | P1/P/G | Candidate from resolved symbol-reference/dependency graph only under sufficient visible scope; exclude registration, callbacks, uncertain templates/macros/indirect references. Advisory unless scope is established closed. |
| design.redundant-factory / single-implementation-interface / single-purpose-template | P2/P | Architecture reviews only, explicitly exclude extension, ABI, injection, test-double and external use cases. |
| tests.exception-swallowed / sleep-based-sync | P2/L | Narrow framework patterns with safeguards, no universal test-style gate. |

See [graph checks](graph-checks.md), [architecture candidates](architecture.md) and [AI-slop candidates](ai-slop.md). The [milestones](../plans/roadmap.md) determine pilot scope.
