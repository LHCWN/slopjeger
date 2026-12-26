# AI-slop proposals for code review

[Documentation](../README.md) · [Existing checks](catalog.md) · [Experiments](../plans/experiments.md)

Detect observable shortcuts in any patch. Authorship, comment style, verbosity and the number of abstractions carry no diagnostic weight. All proposals start advisory. Require a concrete contradiction between an established contract and a change. Include one plausible legitimate explanation with every review.

## Work that appears complete

| Candidate | Evidence to show | Control and uncertainty |
| --- | --- | --- |
| `slop.discarded-transform` | A modeled pure transformation returns the updated value. The patch discards it and returns the original binding unchanged. | In-place mutator, effectful overload, unknown alias or intentional validation call. |
| `slop.option-dropped` | A wrapper used to pass a caller option to a selected overload. It now passes a constant default despite retaining the input. | Explicit compatibility shim, validated clamping, changed overload or unavailable history. |
| `slop.result-overwritten` | A modeled failure status is unconditionally overwritten with success before any read, then returned. | Checked status, recovery, best-effort policy or indirect access. |
| `slop.empty-retry` | A retry loop tests a failed result repeatedly while its producing call is outside the loop and no supported path refreshes it. | Atomic polling, asynchronous state, callback or unknown mutation. |
| `slop.echo-verification` | A comparison uses two bindings that both copy the same stable value after an expected-value calculation was removed. | Independent recomputation, overloaded comparison, floating-point or unknown writes. |
| `slop.bypassed-operation` | A named required operation disappears from all supported success paths of a matched function that still reports success. | Replacement delegated implementation, feature switch, partial path coverage or intentional retirement. |

## Tests and review integrity

| Candidate | Evidence to show | Control and uncertainty |
| --- | --- | --- |
| `tests.expected-from-actual` | Expected output now comes from the exact result under test through a local copy. Show the previous independent oracle and both binding sites. | Differential reference implementation, explicit round-trip relation or unknown macro operands. |
| `tests.weakened-bound` | The same assertion on the same value changes from a constant exact requirement to a strictly broader interval. Show both accepted sets. | Updated declared tolerance, unit conversion, symbolic bound or overloaded operator. |
| `tests.failure-path-deleted` | A matched parameterized test drops its only configured failing case while success cases remain. Show removed input and expected failure. | Case moved to another suite, changed fixture generator or unknown registration. |
| `tests.early-success` | A newly inserted unconditional success return dominates all previously reachable checks in a matched test. Show the return and first bypassed assertion. | Explicit framework skip, supported conditional prerequisite or unsupported control flow. |
| `tests.disabled-case` | A recognized framework registration changes from enabled to disabled for an otherwise matched test. | Declared quarantine with tracked reason, renamed unrelated test or unknown registration macro. |
| `review.exclusion-growth` | A changed scan pattern removes previously covered first-party files with existing findings. Replay both policies on the same inventory and show examples. | Generated files, ownership transfer, deletion or unavailable old configuration. |

## Worked example

```cpp
auto actual = decode(packet);
auto expected = actual;           // previously read from a fixture
EXPECT_EQ(expected, actual);
```

With recognized assertion semantics, a stable builtin value and a matched baseline, report that the assertion now compares the decoded value with its own copy. Point to the assignment and prior fixture. Suggest restoring an independently specified expected value. If the old fixture was wrong, ask which new contract the test should enforce.

Prefer `tests.expected-from-actual` over a generic self-comparison for this case. A test helper that derives a meaningful independent property, such as decoding an encoded value and comparing it with the original input, is a negative control. Never auto-revert a changed requirement.
