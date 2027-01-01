mod failure_paths;
mod iterators;
mod local;
mod lossy_conversion;
mod result_use;
mod syntax;

pub(crate) use syntax::{gtest_assertion, gtest_candidate, gtest_context, gtest_test, Assertion};

pub(crate) const ASSERTION_REGRESSION: &str = "tests.assertion-regression";
pub(crate) const NEW_SUPPRESSION: &str = "review.new-suppression";

pub(crate) fn requires_diff(id: &str) -> bool {
    crate::project::policy::is_history_rule(id)
        || matches!(id, ASSERTION_REGRESSION | NEW_SUPPRESSION)
}

use crate::config::Severity;
pub(crate) use crate::frontend::descendants;
use std::ops::Range;
use tree_sitter::Node;

pub(crate) struct Observation {
    pub range: Range<usize>,
    pub related: Vec<Range<usize>>,
}

pub struct Rule {
    pub id: &'static str,
    pub version: u32,
    pub title: &'static str,
    pub description: &'static str,
    pub evidence: &'static [&'static str],
    pub suggestion: &'static str,
    pub legitimate_if: &'static str,
    pub severity: Severity,
    pub gate_eligible: bool,
    pub(crate) minimal: bool,
    pub(crate) syntax: Option<SyntaxRule>,
    pub(crate) local: Option<local::Check>,
}

pub(crate) struct SyntaxRule {
    pub node_kind: &'static str,
    pub observe: for<'tree> fn(Node<'tree>, &Syntax<'_>) -> Option<Observation>,
}

pub(crate) struct Syntax<'a> {
    pub text: &'a str,
    pub gtest_from: Option<usize>,
    pub gtest_overrides: Vec<&'a str>,
}

pub(crate) use local::{Context as LocalContext, Observation as LocalObservation};

static RULES: &[Rule] = &[
    Rule {
        id: ASSERTION_REGRESSION,
        version: 1,
        title: "GoogleTest assertion weakened",
        description: "A matched test lost a supported check that was present in the base revision.",
        evidence: &["The test and its prior assertion are identifiable in the Git comparison."],
        suggestion: "Review whether the test still checks the intended behavior.",
        legitimate_if: "The behavior is intentionally no longer part of this test's contract.",
        severity: Severity::Warning,
        gate_eligible: false,
        minimal: false,
        syntax: None,
        local: None,
    },
    Rule {
        id: NEW_SUPPRESSION,
        version: 1,
        title: "New or retargeted inline suppression",
        description: "An inline suppression was added or retargeted since the base revision.",
        evidence: &["The current source contains a registered next-line suppression directive."],
        suggestion: "Review the scope and reason for this exception.",
        legitimate_if: "The directive documents an intentional exception or an inaccurate diagnostic.",
        severity: Severity::Warning,
        gate_eligible: false,
        minimal: false,
        syntax: None,
        local: None,
    },
    Rule {
        id: "bug.branch-clone",
        version: 1,
        title: "Identical if and else bodies",
        description: "The explicit if and else bodies have identical syntax.",
        evidence: &["Both branch bodies have the same syntax and token spelling."],
        suggestion: "Check whether each branch performs the intended work. Preserve any effects of evaluating the condition.",
        legitimate_if: "The two cases are intentionally spelled out separately.",
        severity: Severity::Warning,
        gate_eligible: false,
        minimal: true,
        local: None,
        syntax: Some(SyntaxRule { node_kind: "if_statement", observe: syntax::branch_clone }),
    },
    Rule {
        id: "bug.empty-catch",
        version: 1,
        title: "Empty catch handler",
        description: "The catch body is empty.",
        evidence: &["The catch clause contains an empty compound statement."],
        suggestion: "Handle or propagate the exception, or document why ignoring it is appropriate.",
        legitimate_if: "This boundary deliberately absorbs the exception.",
        severity: Severity::Warning,
        gate_eligible: false,
        minimal: true,
        local: None,
        syntax: Some(SyntaxRule { node_kind: "catch_clause", observe: syntax::empty_catch }),
    },
    Rule {
        id: "bug.chained-comparison",
        version: 1,
        title: "Chained relational comparison",
        description: "The result of a relational comparison is the left operand of another comparison.",
        evidence: &["Two relational operators are nested on the left without explicit parentheses."],
        suggestion: "If this is a range test, express the two comparisons explicitly and preserve any operand effects.",
        legitimate_if: "The comparison result is intentionally compared again, or the operators have domain-specific semantics.",
        severity: Severity::Warning,
        gate_eligible: false,
        minimal: true,
        local: None,
        syntax: Some(SyntaxRule { node_kind: "binary_expression", observe: syntax::chained_comparison }),
    },
    Rule {
        id: "simplify.redundant-return",
        version: 1,
        title: "Trailing bare return in a void function",
        description: "The last statement of this void function is a bare return.",
        evidence: &["The return is a direct final statement of an explicitly void function body."],
        suggestion: "Consider letting control reach the end of the body.",
        legitimate_if: "The explicit return marks the intended end of the function.",
        severity: Severity::Info,
        gate_eligible: false,
        minimal: false,
        local: None,
        syntax: Some(SyntaxRule { node_kind: "function_definition", observe: syntax::redundant_return }),
    },
    Rule {
        id: "tests.trivial-assertion",
        version: 1,
        title: "GoogleTest assertion with a constant passing condition",
        description: "This GoogleTest assertion has a constant passing condition.",
        evidence: &["The assertion uses a passing Boolean literal or a supported constant equality."],
        suggestion: "Check an observable result against an independent expectation.",
        legitimate_if: "The test intentionally exercises setup or checks only that the code reaches this statement.",
        severity: Severity::Warning,
        gate_eligible: false,
        minimal: false,
        local: None,
        syntax: Some(SyntaxRule { node_kind: "call_expression", observe: syntax::trivial_assertion }),
    },
    Rule {
        id: "bug.invalidated-iterator",
        version: 1,
        title: "Use of an invalidated standard-container iterator",
        description: "This iterator is used after a container operation invalidates it.",
        evidence: &[],
        suggestion: "Acquire a fresh iterator after the mutation. For erase, use its returned iterator where applicable.",
        legitimate_if: "Review whether the real code reacquires the iterator or uses a different container.",
        severity: Severity::Warning,
        gate_eligible: false,
        minimal: false,
        syntax: None,
        local: Some(iterators::observe),
    },
    Rule {
        id: "errors.lossy-conversion",
        version: 1,
        title: "Typed error converted to absence or generic status",
        description: "This failure branch drops the typed error from the return contract.",
        evidence: &[],
        suggestion: "Check whether callers need the typed error or whether this boundary deliberately translates it.",
        legitimate_if: "This boundary intentionally maps failures to absence or a generic status.",
        severity: Severity::Warning,
        gate_eligible: false,
        minimal: false,
        syntax: None,
        local: Some(lossy_conversion::observe),
    },
    Rule {
        id: "errors.failure-as-success",
        version: 1,
        title: "Failure path returns success",
        description: "This explicit failure path returns a success value.",
        evidence: &[],
        suggestion: "Propagate the failure or make successful recovery visible.",
        legitimate_if: "The caller-facing contract deliberately treats this path as successful.",
        severity: Severity::Warning,
        gate_eligible: false,
        minimal: false,
        syntax: None,
        local: Some(failure_paths::failure_as_success),
    },
    Rule {
        id: "errors.mixed-domain-channels",
        version: 1,
        title: "Domain exception alongside returned failures",
        description: "This function reports domain failures through both an escaping throw and an error return.",
        evidence: &[],
        suggestion: "Check whether callers are expected to handle both channels.",
        legitimate_if: "This boundary documents and supports both failure channels.",
        severity: Severity::Warning,
        gate_eligible: false,
        minimal: false,
        syntax: None,
        local: Some(failure_paths::mixed_domain_channels),
    },
    Rule {
        id: "errors.ignored-result",
        version: 1,
        title: "Fallible or nodiscard result discarded",
        description: "The selected call returns a result that is discarded or overwritten before an explicit use.",
        evidence: &[],
        suggestion: "Inspect the result or document an intentional discard.",
        legitimate_if: "The caller deliberately needs only the operation's effects.",
        severity: Severity::Warning,
        gate_eligible: false,
        minimal: false,
        syntax: None,
        local: Some(result_use::ignored_result),
    },
    Rule {
        id: "errors.placeholder-success",
        version: 1,
        title: "Marked stub returns success",
        description: "This explicitly marked stub returns an unconditional success value.",
        evidence: &[],
        suggestion: "Implement the marked operation or make its unavailable state visible to callers.",
        legitimate_if: "This body is a deliberate test double, example, or no-op.",
        severity: Severity::Warning,
        gate_eligible: false,
        minimal: false,
        syntax: None,
        local: Some(result_use::placeholder_success),
    },

    Rule {
        id: crate::project::policy::ARCHITECTURE,
        version: 1,
        title: "Forbidden component dependency",
        description: "This dependency violates the configured component policy.",
        evidence: &[],
        suggestion: "Check whether this dependency should go through a declared adapter.",
        legitimate_if: "The policy explicitly permits this direction and relation.",
        severity: Severity::Warning,
        gate_eligible: false,
        minimal: false,
        syntax: None,
        local: None,
    },
    Rule {
        id: crate::project::policy::CLONES,
        version: 1,
        title: "Duplicate function body",
        description: "These functions have matching normalized bodies.",
        evidence: &[],
        suggestion: "Review whether one implementation can be shared.",
        legitimate_if: "Separate implementations deliberately preserve distinct APIs or roles.",
        severity: Severity::Warning,
        gate_eligible: false,
        minimal: false,
        syntax: None,
        local: None,
    },
    Rule {
        id: crate::project::policy::CONVENTIONS,
        version: 1,
        title: "Inconsistent error strategy",
        description: "This operation uses a different result carrier from its configured peers.",
        evidence: &[],
        suggestion: "Review whether the operation should follow its peer convention.",
        legitimate_if: "This operation deliberately uses a different caller-facing contract.",
        severity: Severity::Warning,
        gate_eligible: false,
        minimal: false,
        syntax: None,
        local: None,
    },
    Rule {
        id: crate::project::policy::STRATEGY_DRIFT,
        version: 1,
        title: "Error strategy drifts from base peers",
        description: "This operation changes or adds a result carrier that differs from its base peers.",
        evidence: &["The base revision establishes the convention independently of the proposed changes."],
        suggestion: "Review the result contract with the owners of the operation family.",
        legitimate_if: "The family supports multiple contracts or is deliberately migrating.",
        severity: Severity::Warning,
        gate_eligible: false,
        minimal: false,
        syntax: None,
        local: None,
    },
    Rule {
        id: crate::project::policy::NEW_CYCLE,
        version: 1,
        title: "New component cycle",
        description: "This dependency closes a component cycle absent from the base projection.",
        evidence: &["Resolved source edges form a cycle in one compatible projection."],
        suggestion: "Review the direction of this dependency and any available adapters.",
        legitimate_if: "The components are intentionally allowed to depend on each other.",
        severity: Severity::Warning,
        gate_eligible: false,
        minimal: false,
        syntax: None,
        local: None,
    },
    Rule {
        id: crate::project::policy::NEW_HELPER,
        version: 1,
        title: "New helper duplicates an existing body",
        description: "This new helper has the same normalized body as a definition in the base revision.",
        evidence: &["An identifiable original has the same normalized body on both sides."],
        suggestion: "Review whether the new helper can reuse the existing implementation.",
        legitimate_if: "These helpers deliberately preserve separate contracts or ownership.",
        severity: Severity::Warning,
        gate_eligible: false,
        minimal: false,
        syntax: None,
        local: None,
    },
];

pub fn catalog() -> &'static [Rule] {
    RULES
}

pub fn get(id: &str) -> Option<&'static Rule> {
    RULES.iter().find(|rule| rule.id == id)
}

pub(crate) fn is_conditional(kind: &str) -> bool {
    matches!(
        kind,
        "preproc_if" | "preproc_ifdef" | "preproc_else" | "preproc_elif" | "preproc_elifdef"
    )
}

pub(crate) fn children(node: Node<'_>) -> impl Iterator<Item = Node<'_>> {
    let mut cursor = node.walk();
    let first = cursor.goto_first_child().then(|| cursor.node());
    std::iter::successors(first, move |_| {
        cursor.goto_next_sibling().then(|| cursor.node())
    })
}
