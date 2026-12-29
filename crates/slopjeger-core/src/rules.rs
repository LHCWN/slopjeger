pub(crate) mod lossy_conversion;
mod syntax;

pub(crate) use syntax::gtest_name;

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
}

pub(crate) struct SyntaxRule {
    pub node_kind: &'static str,
    pub observe: for<'tree> fn(Node<'tree>, &Syntax<'_>) -> Option<Observation>,
}

pub(crate) struct Syntax<'a> {
    pub text: &'a str,
    pub gtest_from: Option<usize>,
    pub gtest_overrides: &'a [&'a str],
}

static RULES: &[Rule] = &[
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
        syntax: Some(SyntaxRule { node_kind: "call_expression", observe: syntax::trivial_assertion }),
    },
    Rule {
        id: lossy_conversion::ID,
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
