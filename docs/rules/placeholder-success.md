# `errors.placeholder-success`

[Documentation](../README.md) · [M1c validation](../validation/M1c.md)

This advisory rule identifies a free function whose entire executable body is a success return and whose preceding standalone comment explicitly marks the implementation as unfinished.

```cpp
bool publish() {
    // TODO: implement
    return true;
}
```

The rule recognizes a leading `stub` or `not implemented` marker, a standalone `TODO` or `FIXME`, or a TODO/FIXME comment with a word such as `implement` or `stub`. Matching is case-insensitive. A TODO about optimization alone does not establish a stub. The finding points to the original return and the original marker comment.

Recognized success is literal `true` for a Boolean function with no status model, `{}` for a resolved `std::expected`, or the exact configured success literal for an integer or Boolean status. A marker paired with a failure return stays quiet. An integer status without a model yields uncertainty. A comment anywhere in the body identifying a mock, fake, test double, example or no-op exempts the function. Files matched by `scan.gtest_paths` are also exempt.

Use `--only errors.placeholder-success` to select the rule. [Project configuration](../configuration.md)
