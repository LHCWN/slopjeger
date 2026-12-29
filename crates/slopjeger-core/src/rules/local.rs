use super::children;
use crate::frontend::lookup::{plain_identifier, Lookup, SelectedCall, Unresolved};
use crate::frontend::preprocess::{Origin, SourceSpan, TranslationUnit};
use crate::models::{standard_contract, Contract, Registry};
use tree_sitter::Node;

pub(crate) type Check = fn(&Context<'_, '_>) -> Vec<Observation>;

pub(crate) struct Context<'a, 'unit> {
    pub unit: &'unit TranslationUnit,
    pub lookup: &'a Lookup<'unit>,
    pub registry: &'a Registry,
    pub test_path: bool,
}

pub(crate) struct Observation {
    pub primary: SourceSpan,
    pub outcome: Result<Details, &'static str>,
}

pub(crate) struct Details {
    pub evidence: Vec<String>,
    pub related: Vec<Witness>,
}

pub(crate) struct Witness {
    pub origin: Origin,
    pub role: &'static str,
}

impl Witness {
    pub fn new(origin: Origin, role: &'static str) -> Self {
        Self { origin, role }
    }

    pub fn written(span: SourceSpan, role: &'static str) -> Self {
        Self::new(
            Origin {
                spelling: Some(span),
                expansion: None,
            },
            role,
        )
    }
}

impl Context<'_, '_> {
    pub fn functions(&self) -> impl Iterator<Item = (Node<'_>, Node<'_>)> {
        named(self.lookup.tree().root_node()).filter_map(|function| {
            let body = field(function, "body")?;
            (function.kind() == "function_definition"
                && body.kind() == "compound_statement"
                && in_entry(self.unit, function.start_byte()))
            .then_some((function, body))
        })
    }

    pub fn witness(&self, node: Node<'_>, role: &'static str) -> Result<Witness, &'static str> {
        let origin = self
            .unit
            .origin(node.byte_range())
            .ok_or("unmapped_semantic_origin")?;
        Ok(Witness::new(origin, role))
    }

    pub fn at(
        &self,
        node: Node<'_>,
        outcome: Result<Details, &'static str>,
    ) -> Option<Observation> {
        let primary = self.unit.origin(node.byte_range()).and_then(|origin| {
            origin
                .expansion
                .map(|expansion| expansion.invocation.clone())
                .or(origin.spelling)
        });
        if let Some(primary) = primary {
            return (primary.path.as_ref() == self.unit.entry)
                .then_some(Observation { primary, outcome });
        }
        let primary = self.unit.origin(node.child(0)?.byte_range())?.spelling?;
        (primary.path.as_ref() == self.unit.entry).then_some(Observation {
            primary,
            outcome: Err(outcome.err().unwrap_or("unmapped_semantic_origin")),
        })
    }

    pub fn outward(&self, function: Node<'_>) -> Result<(String, Option<Contract>), &'static str> {
        let lookup = self.lookup;
        let result = lookup
            .function_result(function)
            .map_err(|_| "unresolved_return_contract")?;
        let contract = if let Some(contract) = standard_contract(&result) {
            Some(contract)
        } else if matches!(result.as_str(), "int" | "int const" | "bool" | "bool const") {
            let signature = lookup
                .function_signature(function, result.clone())
                .map_err(|_| "unresolved_return_contract")?;
            self.registry
                .classify_signature(&signature)
                .map(|model| model.contract)
        } else {
            None
        };
        Ok((result, contract))
    }
}

pub(super) struct Binding<'tree> {
    pub name: Node<'tree>,
    pub call: Node<'tree>,
    pub index: usize,
    pub constant: bool,
}

pub(super) fn call_witnesses(call: &SelectedCall) -> [Witness; 2] {
    [
        Witness::new(call.origin.clone(), "call"),
        Witness::new(call.declaration.origin.clone(), "selected_declaration"),
    ]
}

pub(super) fn signature_evidence(call: &SelectedCall) -> String {
    let signature = &call.declaration.signature;
    format!(
        "The selected overload {}({}) returns {}.",
        signature.name,
        signature.parameters.join(", "),
        signature.result
    )
}

pub(super) fn field<'tree>(node: Node<'tree>, name: &str) -> Option<Node<'tree>> {
    node.child_by_field_name(name)
}

pub(super) fn named(node: Node<'_>) -> impl Iterator<Item = Node<'_>> {
    children(node).filter(|child| child.is_named() && child.kind() != "comment")
}

pub(super) fn in_entry(unit: &TranslationUnit, start: usize) -> bool {
    unit.origin(start..start + 1)
        .and_then(|origin| origin.spelling)
        .is_some_and(|span| span.path.as_ref() == unit.entry)
}

pub(super) fn binding<'tree>(
    node: Node<'tree>,
    text: &str,
    index: usize,
) -> Option<Binding<'tree>> {
    if node.kind() != "declaration" || node.has_error() {
        return None;
    }
    let ty = field(node, "type")?;
    let decl = field(node, "declarator")?;
    let mut constant = false;
    if &text[ty.byte_range()] != "auto"
        || decl.kind() != "init_declarator"
        || named(node).any(|part| {
            if part == ty || part == decl {
                return false;
            }
            if part.kind() == "type_qualifier" && &text[part.byte_range()] == "const" && !constant {
                constant = true;
                return false;
            }
            true
        })
    {
        return None;
    }
    let name = field(decl, "declarator")?;
    let call = unparenthesize(field(decl, "value")?);
    (name.kind() == "identifier"
        && plain_identifier(&text[name.byte_range()])
        && call.kind() == "call_expression")
        .then_some(Binding {
            name,
            call,
            index,
            constant,
        })
}

pub(super) fn unparenthesize(mut node: Node<'_>) -> Node<'_> {
    while node.kind() == "parenthesized_expression" {
        let Some(inner) = named(node).next() else {
            break;
        };
        node = inner;
    }
    node
}

pub(super) fn condition(node: Node<'_>) -> Option<(Node<'_>, Node<'_>)> {
    if node.kind() != "if_statement"
        || node.has_error()
        || children(node).any(|token| matches!(token.kind(), "constexpr" | "consteval"))
    {
        return None;
    }
    let condition = field(node, "condition")?;
    let value = field(condition, "value")?;
    named(condition)
        .eq([value])
        .then_some((condition, unparenthesize(value)))
}

pub(super) fn sole_statement(node: Node<'_>) -> Option<Node<'_>> {
    if node.kind() != "compound_statement" {
        return Some(node);
    }
    let mut statements = named(node);
    let child = statements.next()?;
    statements.next().is_none().then_some(child)
}

pub(super) fn returned(node: Node<'_>) -> Option<Node<'_>> {
    (node.kind() == "return_statement" && !node.has_error())
        .then(|| named(node).next().map(unparenthesize))
        .flatten()
}

pub(super) fn empty_list(node: Node<'_>) -> bool {
    node.kind() == "initializer_list" && named(node).next().is_none()
}

pub(super) fn success_value(node: Node<'_>, text: &str, result: &str, contract: Contract) -> bool {
    match contract {
        Contract::Expected => empty_list(node),
        Contract::Status { success } => status_literal(node, text, result) == Some(success),
        _ => false,
    }
}

/// Visit the immediate statements until a direct exit or a control-flow
/// construct for which fallthrough or re-entry is unknown.
pub(super) fn straight_line<'tree, 'source>(
    body: Node<'tree>,
    text: &'source str,
) -> impl Iterator<Item = Node<'tree>> + use<'tree, 'source> {
    named(body).scan(false, move |ended, statement| {
        if *ended {
            return None;
        }
        *ended = exits(statement)
            || matches!(
                statement.kind(),
                "goto_statement" | "labeled_statement" | "compound_statement" | "switch_statement"
            )
            || (matches!(statement.kind(), "if_statement" | "try_statement") || is_loop(statement))
                && branch_flow(statement, text, 64) != Flow::Next;
        Some(statement)
    })
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Flow {
    Next,
    Exit,
    Unknown,
}

/// Inspect structured branches only. A jump, label, or unsupported construct
/// before a return can invalidate a fallthrough claim.
fn branch_flow(statement: Node<'_>, text: &str, remaining: usize) -> Flow {
    if remaining == 0 || statement.has_error() {
        return Flow::Unknown;
    }
    if exits(statement) {
        return Flow::Exit;
    }
    match statement.kind() {
        "compound_statement" => named(statement)
            .map(|child| branch_flow(child, text, remaining - 1))
            .find(|flow| *flow != Flow::Next)
            .unwrap_or(Flow::Next),
        "if_statement" => {
            let Some((_, predicate)) = condition(statement) else {
                return Flow::Unknown;
            };
            let yes = || {
                field(statement, "consequence").map_or(Flow::Unknown, |branch| {
                    branch_flow(branch, text, remaining - 1)
                })
            };
            let no = || {
                field(statement, "alternative")
                    .and_then(|branch| named(branch).next())
                    .map_or(Flow::Next, |branch| {
                        branch_flow(branch, text, remaining - 1)
                    })
            };
            match known_truth(predicate, text) {
                Some(true) => yes(),
                Some(false) => no(),
                None => match (yes(), no()) {
                    (Flow::Exit, Flow::Exit) => Flow::Exit,
                    (Flow::Unknown, _) | (_, Flow::Unknown) => Flow::Unknown,
                    _ => Flow::Next,
                },
            }
        }
        "try_statement" => {
            let Some(body) = field(statement, "body") else {
                return Flow::Unknown;
            };
            let normal = branch_flow(body, text, remaining - 1);
            let known_handlers = named(statement)
                .filter(|child| child.kind() == "catch_clause")
                .all(|handler| {
                    let flow = field(handler, "body").map_or(Flow::Unknown, |branch| {
                        branch_flow(branch, text, remaining - 1)
                    });
                    // After a terminating body, fallthrough would require a
                    // reachable handler. The walker has no such proof.
                    flow == Flow::Exit || flow == Flow::Next && normal == Flow::Next
                });
            if known_handlers {
                normal
            } else {
                Flow::Unknown
            }
        }
        "while_statement" | "for_statement" if loop_truth(statement, text) == Some(false) => {
            Flow::Next
        }
        "do_statement" => {
            match field(statement, "body").map(|body| branch_flow(body, text, remaining - 1)) {
                Some(Flow::Exit) => Flow::Exit,
                Some(Flow::Next) if loop_truth(statement, text) == Some(false) => Flow::Next,
                _ => Flow::Unknown,
            }
        }
        "declaration" | "expression_statement" | "empty_statement" => Flow::Next,
        _ => Flow::Unknown,
    }
}

fn is_loop(statement: Node<'_>) -> bool {
    matches!(
        statement.kind(),
        "for_statement" | "for_range_loop" | "while_statement" | "do_statement"
    )
}

fn loop_truth(statement: Node<'_>, text: &str) -> Option<bool> {
    let condition = field(statement, "condition")?;
    let value = if condition.kind() == "condition_clause" {
        let value = field(condition, "value")?;
        if !named(condition).eq([value]) {
            return None;
        }
        value
    } else {
        condition
    };
    known_truth(unparenthesize(value), text)
}

pub(super) fn lookup_reason(reason: Unresolved) -> &'static str {
    match reason {
        Unresolved::NoCandidate => "no_call_candidate",
        Unresolved::Candidates(_) => "unresolved_overload",
        Unresolved::UnmappedOrigin => "unmapped_semantic_origin",
        _ => "unsupported_call_lookup",
    }
}

pub(super) fn known_truth(node: Node<'_>, text: &str) -> Option<bool> {
    match node.kind() {
        "true" => Some(true),
        "false" => Some(false),
        _ => status_literal(node, text, "int").map(|value| value != 0),
    }
}

fn exits(statement: Node<'_>) -> bool {
    matches!(
        statement.kind(),
        "return_statement" | "co_return_statement" | "throw_statement"
    )
}

pub(super) fn status_literal(node: Node<'_>, text: &str, result: &str) -> Option<i32> {
    let spelling = &text[node.byte_range()];
    match (result, spelling) {
        ("bool" | "bool const", "true") => Some(1),
        ("bool" | "bool const", "false") => Some(0),
        ("int" | "int const", _) => {
            let (negative, digits) = match node.kind() {
                "number_literal" => match spelling.strip_prefix('-') {
                    Some(digits) => (true, digits),
                    None => (false, spelling),
                },
                "unary_expression" if field(node, "operator")?.kind() == "-" => {
                    let operand = unparenthesize(field(node, "argument")?);
                    if operand.kind() != "number_literal" {
                        return None;
                    }
                    (true, &text[operand.byte_range()])
                }
                _ => return None,
            };
            if digits.len() > 1 && digits.starts_with('0')
                || !digits.bytes().all(|byte| byte.is_ascii_digit())
            {
                return None;
            }
            let magnitude = i64::from(digits.parse::<u32>().ok()?);
            i32::try_from(if negative { -magnitude } else { magnitude }).ok()
        }
        _ => None,
    }
}

pub(super) fn negated_binding<'tree>(
    guard: Node<'tree>,
    text: &str,
) -> Option<(Node<'tree>, bool)> {
    if guard.kind() != "unary_expression"
        || !matches!(field(guard, "operator")?.kind(), "!" | "not")
    {
        return None;
    }
    let tested = unparenthesize(field(guard, "argument")?);
    let member = tested.kind() == "call_expression";
    let name = if member {
        let access = field(tested, "function")?;
        let dot = field(access, "operator")?;
        if access.kind() != "field_expression"
            || dot.kind() != "."
            || &text[field(access, "field")?.byte_range()] != "has_value"
            || named(field(tested, "arguments")?).next().is_some()
        {
            return None;
        }
        field(access, "argument")?
    } else {
        tested
    };
    (name.kind() == "identifier").then_some((name, member))
}
