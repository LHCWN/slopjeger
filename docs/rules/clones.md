# Structural comparison and false completeness

[Documentation](../README.md)

## design.duplicate-body

Enable the rule with `slopjeger check . --only design.duplicate-body`. It compares flat free-function bodies with simple parameters, primitive local initializers, supported expressions and returns. A body needs at least three statements and sixteen tokens. It normalizes local bindings by declaration order and keeps signature types, operators, literal spellings and selected external-call identities. Comments and spacing have no effect. The same normalized bytes must be present on both sides of a hash match.

Each group yields one advisory finding with the group size and up to eight other original definition sites. Bodies with unmapped macro expansions or nested bindings fall outside the supported matching shapes. A failed callee lookup in an otherwise eligible body produces `unresolved_clone_callee` at the original call. The clone check skips standalone preprocessing for configured test paths. Production includes and other enabled checks may still require those files. Use the scan exclusions for generated files and fixtures. Results establish shared structure within the supplied scope. [Project evidence](../validation/M2.md)

## design.duplicate-new-helper

`slopjeger check . --diff HEAD --only design.duplicate-new-helper` applies the same normalization to the two snapshots. A new, uniquely named helper must match a body from the base revision whose original definition can still be paired in the worktree. The finding cites the original in both snapshots. Simultaneously added clones and ambiguous definitions or moves do not establish which helper came first. The rule requires project-wide production discovery and supported definitions. [Project history replay](../validation/M3.md#project-history-replay)

## Exact normalized clone detection

Start with exact normalized function-body clones (Type I/limited Type II), not semantic equivalence or expensive near-clone detection.

1. Extract supported function definitions, require a reasonable token/statement minimum (provisional thresholds to tune), exclude generated/mocks/known boilerplate by policy and unsupported preprocessing.
2. Produce deterministic normalized tokens or structural encoding. Ignore whitespace/comments for structural comparison. Rename only locally resolved parameter/local binding IDs following declaration order, including scope/shadowing. Keep call/member/global identifiers, operators, type-sensitive constructs, literals and relevant syntax. Store signature/role separately as context.
3. Hash normalized representation and use a hash bucket index; never compare every pair. Verify normalized content before reporting collision matches. Avoid quadratic pair-wise reporting; emit one group with related occurrences and cap display evidence without losing count.
4. For new helper case, prefer an unchanged base peer and report the new member first. Use symbol/overload lookup and dependency visibility where available to qualify whether reuse is plausible. A matching hash is evidence of structure only; it does not establish equivalent behavior or valid substitution.
5. Consider near-clone candidate retrieval using fingerprints or shingles only if exact clones prove useful. Do not add embedding/LLM similarity to MVP.

Implement cheap tests of invariance to whitespace/local renames and non-invariance to operator/literal/callee/binding changes; use adversarial shadowing, captures, templates, overloads and conditionally compiled bodies.

## False completeness and bypass resistance

The agent should be asked to solve the problem, not merely silence a detector. Prioritize patterns with concrete evidence:
- a success-returning stub with explicit not-implemented marker;
- known error converted to success with no recovery evidence;
- newly trivialized assertion or removal of last known assertion from matched test;
- a newly introduced suppression of a finding or explicit weakening of the linter policy.

Do not reject all TODOs, all tests with no assertion, or all suppressions. The same logic may legitimately be moved into a fixture or helper. A test that exercises an operation expected not to crash can be valid. Make role and limitations visible; human review is needed for questionable intent.

For test checks start with GoogleTest's recognized idioms, then add Catch2 models if motivated. Detect assertion macros only within supported syntactic shapes and declared test/framework context; do not assume macro expansions. Use source snippets and old/new locations for regression hints.

No single score to maximize; keep findings actionable and independent. Do not auto-update baseline, mark findings accepted, remove assertions, or lower thresholds on behalf of an agent. Suppressions require a reason and are reviewable.
