# Standard-container iterator invalidation

[`bug.invalidated-iterator` in the rule catalog](catalog.md#correctness)

Enable this advisory check with `--only bug.invalidated-iterator` or select it in project policy. A finding points to the use of the iterator. Its related locations use the roles `iterator_acquisition` and `invalidating_call` for the original byte ranges of those calls.

```sh
slopjeger check --root crates/slopjeger-cli/tests/fixtures/invalidated-iterator \
  --only bug.invalidated-iterator --format json
```

The model uses standard-container names and selected member signatures from Pathologist's container catalog. Iterator guarantees come from the C++ draft. [Pathologist model inventory](../../crates/slopjeger-core/THIRD_PARTY.md)

| Container | Guarantees used by the rule |
| --- | --- |
| `vector` | Appending invalidates the previous past-the-end iterator. Existing element iterators survive an append without reallocation, so a possible reallocation alone yields no finding. `reserve` reallocates when the requested capacity exceeds the current capacity. [Modifiers](https://eel.is/c++draft/vector.modifiers) · [Capacity](https://eel.is/c++draft/vector.capacity) |
| `deque` | Inserting at either end invalidates iterators and preserves references to existing elements. Inserting in the middle invalidates both. [Modifiers](https://eel.is/c++draft/deque.modifiers) |
| `list`, `forward_list` | Insertion preserves iterators. `forward_list::erase_after(it)` invalidates the iterator to the erased successor and preserves `it`. Clearing invalidates iterators to elements. [List modifiers](https://eel.is/c++draft/list.modifiers) · [Forward list modifiers](https://eel.is/c++draft/forward.list.modifiers) · [Sequence requirements](https://eel.is/c++draft/sequence.reqmts) |
| `map`, `multimap`, `set`, `multiset` | Insertion preserves iterators. Erasing an element invalidates its iterator. [Associative requirements](https://eel.is/c++draft/associative.reqmts) |
| `unordered_map`, `unordered_multimap`, `unordered_set`, `unordered_multiset` | Rehashing invalidates iterators and preserves references to elements. An insertion that might rehash yields no finding. Erasing an element invalidates its iterator. [Unordered associative requirements](https://eel.is/c++draft/unord.req) |

The check follows an `auto` iterator from `begin`, `end`, `cbegin`, `cend`, or a supported associative lookup. It recognizes explicitly named `std::` containers with scalar template arguments and their modeled standard header. It follows direct statements in the outer body of a top-level free function. A guard that returns on `it == values.end()` establishes that the continuing path has an element iterator. A fresh assignment such as `it = values.erase(it)` ends tracking of the old iterator.

After invalidation, the check looks for uses within evaluated return expressions, conditions, initializers and call arguments. It requires the iterator binding to still be stale when the use is evaluated. Short-circuit operands without a known evaluation path and unevaluated operands such as `sizeof(*it)` yield no finding.

The check stops at unresolved calls, unsupported control flow or unrecognized mutations. It currently has no capacity or load-factor analysis, alias tracking, range-erase analysis, or tracking across `swap` and `splice`. A swap can preserve an element iterator while transferring it to the other container. Custom types, macro-expanded sequences, pointers and element references are outside the current check. [General container requirements](https://eel.is/c++draft/container.requirements.general)
