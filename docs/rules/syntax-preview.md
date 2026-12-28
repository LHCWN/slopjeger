# Syntax preview rules

[Documentation](../README.md) · [Configuration](../configuration.md)

Each rule produces advisory findings from original C++ syntax. Related locations point to evidence in the same file. Conditional preprocessing regions are left for later semantic analysis.

## bug.branch-clone

Reports an explicit `if` and `else` whose bodies have matching syntax and token spelling. Whitespace and comments can differ. The finding points to the `if` and includes the two body ranges.

```cpp
if (retry()) {
    return 1;
} else {
    return 1;
}
```

Changing one return value makes the branches distinct. The comparison preserves identifiers, literals and braces. A direct `else if` is considered separately if it has its own explicit `else`. Review the condition for side effects before changing control flow.

## bug.empty-catch

Reports a `catch` with an empty body. A comment in the handler or body can document intentional exception handling. A statement in the body also prevents a finding.

```cpp
try {
    refresh();
} catch (...) {
}
```

Review whether to propagate, handle or deliberately absorb the exception.

## bug.chained-comparison

Reports a comparison whose left operand is another unparenthesized relational comparison. It covers `<`, `<=`, `>` and `>=` and reports the outermost expression of each chain.

```cpp
return lower < value < upper;
```

For built-in comparisons the left comparison is evaluated first. A range check usually compares `lower < value` and `value < upper` separately. Preserve operand evaluation effects and consider overloaded operators.

## simplify.redundant-return

Reports a trailing, bare `return;` directly inside the body of a function declared with an explicit leading `void`.

```cpp
void refresh() {
    reload();
    return;
}
```

The preview leaves early returns, labeled statements, lambdas, function templates, coroutines, trailing return types and bodies containing preprocessor directives outside this check.

## tests.trivial-assertion

Reports passing Boolean literals and a narrow set of constant equalities inside GoogleTest `TEST`, `TEST_F`, `TEST_P`, `TYPED_TEST` and `TYPED_TEST_P` bodies. The file must directly include `gtest/gtest.h` or match `scan.gtest_paths`.

```cpp
#include <gtest/gtest.h>
TEST(Cache, InitialState) {
    EXPECT_TRUE(true);
}
```

Supported assertions are `ASSERT_TRUE`, `EXPECT_TRUE`, `ASSERT_FALSE`, `EXPECT_FALSE`, `ASSERT_EQ` and `EXPECT_EQ`. Equality covers identical Boolean literals or identical small unsuffixed decimal integers. Assertions using local variables, user-defined literals, wrapper macros, locally redefined assertion macros or nested lambdas are outside the supported subset.
