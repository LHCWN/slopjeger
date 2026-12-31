use super::{children, descendants, Observation, Syntax};
use tree_sitter::Node;

fn field<'a>(node: Node<'a>, name: &str) -> Option<Node<'a>> {
    node.child_by_field_name(name)
}

fn text<'a>(node: Node<'_>, source: &'a str) -> &'a str {
    &source[node.byte_range()]
}

pub(super) fn branch_clone(node: Node<'_>, source: &Syntax<'_>) -> Option<Observation> {
    let consequence = field(node, "consequence")?;
    let alternative = field(node, "alternative")?;
    let alternative = children(alternative).find(|child| child.is_named() && !child.is_extra())?;
    if alternative.kind() == "if_statement" || consequence.kind() == "if_statement" {
        return None;
    }
    let tokens = |body| descendants(body).filter(|token| !token.is_extra());
    let mut left = tokens(consequence);
    let mut right = tokens(alternative);
    loop {
        match (left.next(), right.next()) {
            (Some(a), Some(b))
                if a.kind_id() == b.kind_id()
                    && !a.kind().starts_with("preproc_")
                    && (a.child_count() != 0 || text(a, source.text) == text(b, source.text)) => {}
            (None, None) => break,
            _ => return None,
        }
    }
    Some(Observation {
        range: node.byte_range(),
        related: vec![consequence.byte_range(), alternative.byte_range()],
    })
}

pub(super) fn empty_catch(node: Node<'_>, _: &Syntax<'_>) -> Option<Observation> {
    let body = field(node, "body")?;
    let empty = children(body).all(|child| matches!(child.kind(), "{" | "}"));
    // A comment on the handler or in the body may document intentional recovery.
    (empty && !children(node).any(|child| child.kind() == "comment")).then(|| Observation {
        range: node.byte_range(),
        related: vec![body.byte_range()],
    })
}

fn is_relational(node: Node<'_>) -> bool {
    node.kind() == "binary_expression"
        && field(node, "operator")
            .is_some_and(|operator| matches!(operator.kind(), "<" | "<=" | ">" | ">="))
}

pub(super) fn chained_comparison(node: Node<'_>, _: &Syntax<'_>) -> Option<Observation> {
    let left = field(node, "left")?;
    let nested = node
        .parent()
        .is_some_and(|parent| is_relational(parent) && field(parent, "left") == Some(node));
    (is_relational(node) && is_relational(left) && !nested).then(|| Observation {
        range: node.byte_range(),
        related: vec![left.byte_range()],
    })
}

pub(super) fn redundant_return(node: Node<'_>, source: &Syntax<'_>) -> Option<Observation> {
    let declared = field(node, "type")?;
    let declarator = field(node, "declarator")?;
    let name = field(declarator, "declarator")?;
    let body = field(node, "body")?;
    if declared.kind() != "primitive_type"
        || text(declared, source.text) != "void"
        || declarator.kind() != "function_declarator"
        || !matches!(
            name.kind(),
            "identifier" | "field_identifier" | "qualified_identifier"
        )
        || children(declarator).any(|child| child.kind() == "trailing_return_type")
        || node
            .parent()
            .is_some_and(|parent| parent.kind() == "template_declaration")
        || body.kind() != "compound_statement"
    {
        return None;
    }
    let last = children(body)
        .filter(|child| child.is_named() && !child.is_extra())
        .last()?;
    if last.kind() != "return_statement"
        || children(last).any(|child| !matches!(child.kind(), "return" | ";" | "comment"))
        || descendants(body).any(|child| {
            matches!(
                child.kind(),
                "co_return_statement" | "co_await_expression" | "co_yield_statement"
            ) || child.kind().starts_with("preproc_")
        })
    {
        return None;
    }
    Some(Observation {
        range: last.byte_range(),
        related: Vec::new(),
    })
}

const TESTS: &[&str] = &["TEST", "TEST_F", "TEST_P", "TYPED_TEST", "TYPED_TEST_P"];
const TRUE: &[&str] = &["ASSERT_TRUE", "EXPECT_TRUE"];
const FALSE: &[&str] = &["ASSERT_FALSE", "EXPECT_FALSE"];
const EQUAL: &[&str] = &["ASSERT_EQ", "EXPECT_EQ"];

pub(crate) fn gtest_name(name: &str) -> bool {
    [TESTS, TRUE, FALSE, EQUAL]
        .iter()
        .any(|names| names.contains(&name))
}

pub(crate) fn gtest_candidate(text: &str, configured: bool) -> bool {
    configured || text.contains("gtest/gtest.h")
}

pub(crate) fn gtest_context<'a>(root: Node<'_>, text: &'a str, configured: bool) -> Syntax<'a> {
    let mut gtest_from = configured.then_some(0);
    let mut gtest_overrides = Vec::new();
    for node in descendants(root) {
        match node.kind() {
            "preproc_include" if node.parent() == Some(root) && !node.has_error() => {
                if let Some(path) = node.child_by_field_name("path") {
                    if matches!(
                        &text[path.byte_range()],
                        "<gtest/gtest.h>" | "\"gtest/gtest.h\""
                    ) {
                        gtest_from.get_or_insert(node.end_byte());
                    }
                }
            }
            "preproc_def" | "preproc_function_def" => {
                if let Some(name) = node.child_by_field_name("name") {
                    let name = &text[name.byte_range()];
                    if gtest_name(name) {
                        gtest_overrides.push(name);
                    }
                }
            }
            "preproc_call" => {
                let Some(directive) = node.child_by_field_name("directive") else {
                    continue;
                };
                if text[directive.byte_range()].trim_start_matches('#').trim() != "undef" {
                    continue;
                }
                if let Some(argument) = node.child_by_field_name("argument") {
                    // The grammar may include a trailing line comment in the argument.
                    let spelling = &text[argument.byte_range()];
                    let name = spelling.split("//").next().unwrap_or_default().trim();
                    if gtest_name(name) {
                        gtest_overrides.push(name);
                    }
                }
            }
            _ => {}
        }
    }
    Syntax {
        text,
        gtest_from,
        gtest_overrides,
    }
}

pub(super) fn trivial_assertion(node: Node<'_>, source: &Syntax<'_>) -> Option<Observation> {
    if !gtest_assertion(node, source)?.passing {
        return None;
    }
    let mut scope = node.parent()?;
    while !matches!(scope.kind(), "function_definition" | "lambda_expression") {
        scope = scope.parent()?;
    }
    gtest_test(scope, source)?;
    Some(Observation {
        range: node.byte_range(),
        related: Vec::new(),
    })
}

pub(crate) struct Assertion {
    pub passing: bool,
    pub literal_true: bool,
}

pub(crate) fn gtest_assertion(node: Node<'_>, source: &Syntax<'_>) -> Option<Assertion> {
    if node.kind() != "call_expression"
        || source
            .gtest_from
            .is_none_or(|offset| node.start_byte() < offset)
    {
        return None;
    }
    let function = field(node, "function")?;
    let name = text(function, source.text);
    if function.kind() != "identifier"
        || ![TRUE, FALSE, EQUAL]
            .iter()
            .any(|names| names.contains(&name))
        || source.gtest_overrides.contains(&name)
        || node.has_error()
    {
        return None;
    }
    let mut args = children(field(node, "arguments")?)
        .filter(|child| child.is_named() && !child.is_extra())
        .map(unparen);
    let first = args.next()?;
    let (passing, literal_true) = match args.next() {
        None if TRUE.contains(&name) => {
            let literal_true = first.kind() == "true";
            (
                literal_true || constant_equality(first, source.text),
                literal_true,
            )
        }
        None if FALSE.contains(&name) => (first.kind() == "false", false),
        Some(second) if EQUAL.contains(&name) && args.next().is_none() => {
            (equal_literals(first, second, source.text), false)
        }
        _ => return None,
    };
    Some(Assertion {
        passing,
        literal_true,
    })
}

pub(crate) fn gtest_test<'tree>(test: Node<'tree>, source: &Syntax<'_>) -> Option<Node<'tree>> {
    if test.kind() != "function_definition" || field(test, "type").is_some() {
        return None;
    }
    let declarator = field(test, "declarator")?;
    let name = field(declarator, "declarator")?;
    if name.kind() != "identifier"
        || !TESTS.contains(&text(name, source.text))
        || source.gtest_overrides.contains(&text(name, source.text))
        || children(field(declarator, "parameters")?)
            .filter(|child| child.is_named() && !child.is_extra())
            .count()
            != 2
    {
        return None;
    }
    field(test, "body")
}

fn unparen(mut node: Node<'_>) -> Node<'_> {
    while node.kind() == "parenthesized_expression" {
        let Some(inner) = children(node).find(|child| child.is_named() && !child.is_extra()) else {
            break;
        };
        node = inner;
    }
    node
}

fn constant_equality(node: Node<'_>, source: &str) -> bool {
    node.kind() == "binary_expression"
        && field(node, "operator").is_some_and(|operator| operator.kind() == "==")
        && field(node, "left")
            .zip(field(node, "right"))
            .is_some_and(|(left, right)| equal_literals(unparen(left), unparen(right), source))
}

fn equal_literals(left: Node<'_>, right: Node<'_>, source: &str) -> bool {
    if left.kind() != right.kind() {
        return false;
    }
    match left.kind() {
        "true" | "false" => true,
        "number_literal" => {
            let spelling = text(left, source);
            // Small unsuffixed base-ten integers avoid octal, floating,
            // user-defined literal and implementation-width questions.
            (spelling == "0"
                || (!spelling.starts_with('0')
                    && spelling.len() <= 4
                    && spelling.bytes().all(|byte| byte.is_ascii_digit())))
                && spelling == text(right, source)
        }
        _ => false,
    }
}
