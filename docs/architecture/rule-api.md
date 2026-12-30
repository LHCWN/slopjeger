# Models and rule API

[Documentation](../README.md)

## Library and project function models

Reuse successful Pathologist function-model ideas and tested library knowledge, but design a **small descriptive registry** rather than a generalized model/effects interpreter. Models are matched against resolved function/type identity or explicitly supported signature/qualified-name patterns; not by a substring of a function name. Include overload arity/parameter type constraints when needed. A model describes just what a concrete lint check uses, for example:

| Model field | Examples and use |
| --- | --- |
| Return/contract classification | expected-like, optional presence, status code, bool status, domain throwable, ordinary predicate |
| Success/failure predicate | zero means success, method `.ok()`, `.has_value()`, nonzero error value; recognized guard shapes |
| Relevant result operations | error extraction, success extraction, failure wrapping, deliberate conversion/redaction |
| Parameter or result roles | output error parameter, predicate argument, documented non-null return when successful |
| Observable API category | logging, allocator/factory, test assertion, synchronization wrapper, approved boundary adapter |
| Narrow effects if a rule needs them | explicit argument mutation/consumption in known supported cases; unknown effects stay unknown |

Prefer declarative typed Rust structs and a versioned small TOML/JSON schema. Built-in models for selected standard library calls/types, GoogleTest idioms, project/LLVM/Abseil error adapters only after their contracts are verified. Allow project-defined models in config; validate signatures, conflicting definitions, scope, success conventions and provenance. Prefer a matching exact project signature over a broader built-in pattern. Reject contradictory definitions for the same identity or equally specific matches. Do not assume all similarly named APIs share a contract. Do not parse an arbitrary effect language, simulate aliasing, infer generic memory transfer, or import the solver-specific portion of a Pathologist Function Model. A documented unknown model is preferable to a false assumption. Model-driven diagnostics cite the concrete matched declaration/model and supported flow.

### Implemented registry

The core registry takes typed entries keyed by a namespace-qualified name, all declared parameter types and the result type. It normalizes leading global qualification, the position of `const` and top-level `const` on by-value parameters. It retains pointee and reference qualifiers. An empty parameter list and a sole `void` spell the same signature. Configured type spellings exclude declaration specifiers such as `static` and `extern`. Configured status contracts declare the success value for an `int` or a `bool` result. Conflicting entries for the same normalized signature fail validation.

Model selection takes a selected call from the lookup API. An exact configured entry takes precedence over the built-in contracts for resolved `std::expected` and `std::optional` result types. The selected call carries the declaration, any visible `[[nodiscard]]` evidence and the model's provenance. Project policy loads exact status and logging signatures, domain exception types and exception boundary names. Local rules also use the signature of the enclosing function to match configured outward status contracts. [Configuration](../configuration.md)

## Rule interface and requirements

Suggested shape (refine ownership in ADR):

```rust
pub enum RuleInput<'a> {
    Syntax(&'a SyntaxContext<'a>),
    Local(&'a LocalContext<'a>),
    Project(&'a ProjectContext<'a>),
    History(&'a ComparisonContext<'a>),
}

pub trait Rule: Send + Sync {
    fn meta(&self) -> &'static RuleMeta;
    fn requirements(&self) -> Requirements;
    fn check(&self, input: RuleInput<'_>, out: &mut Observations);
}
```

Each registration declares one execution phase. Validate input compatibility at planning time. A history context carries separate base and current summaries and their correspondence. The output sink collects candidate findings and abstention reasons.

Requirements select raw/preprocessed syntax, symbol/type/overload lookup, lightweight local facts, model registry, particular dependency edge kinds, project summaries or diff. Compute the dependency closure of required facilities once; disabled rules must not trigger unused stages. Use Tree-sitter queries for candidates and Rust functions for semantic/graph checks. Document each rule's positives, exceptions, evidence, unknown states and blocking eligibility.

The [shared rule plan](../plans/shared-rules-and-security.md#m5--shared-rules) proposes versioned declarations over a small set of supported matchers and the existing requirements mechanism. Rules needing new semantic facts start with a native producer. The [extension design](../plans/rule-extension.md#rule-authoring-and-extension) defines how to evaluate a bounded DSL and a Python authoring API against the same typed rule representation. Keep the same source and policy boundaries for every authoring option.

Expose typed facts and evidence that several rules can use. Keep project policy in rule declarations or configuration. A resolved include can support both a canonical spelling rule and a delimiter rule over a header group. Prove reuse with independently specified policies and preserve source attribution, unknown results and demand-driven analysis. [Reusable matcher design](../plans/rule-extension.md#reusable-matcher-design)
