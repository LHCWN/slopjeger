use super::children;
use crate::frontend::lookup::{
    plain_identifier, spells_standard_nullopt, Lookup, SelectedCall, Unresolved,
};
use crate::frontend::preprocess::{SourceSpan, TranslationUnit};
use crate::models::{standard_contract, Contract, Registry};
use std::collections::BTreeMap;
use tree_sitter::Node;

pub(crate) const ID: &str = "errors.lossy-conversion";

pub(crate) struct Observation {
    pub primary: SourceSpan,
    pub outcome: Result<Loss, &'static str>,
}

pub(crate) struct Loss {
    pub binding: SourceSpan,
    pub guard: SourceSpan,
    pub call: SelectedCall,
    pub outward_type: String,
    pub conversion: String,
}

struct Binding<'tree> {
    name: Node<'tree>,
    call: Node<'tree>,
    index: usize,
}

struct GuardedReturn<'tree> {
    condition: Node<'tree>,
    tested: Node<'tree>,
    member: bool,
    statement: Node<'tree>,
    expression: Node<'tree>,
}

pub(crate) fn observe(
    unit: &TranslationUnit,
    lookup: &Lookup<'_>,
    registry: &Registry,
) -> Vec<Observation> {
    let root = lookup.tree().root_node();
    let text = unit.text();
    let mut observations = Vec::new();

    for function in named(root).filter(|node| node.kind() == "function_definition") {
        let Some(body) = field(function, "body").filter(|node| node.kind() == "compound_statement")
        else {
            continue;
        };
        // Analyze each entry in its own context. Included code supplies
        // declarations and macro evidence for the entry.
        if !in_entry(unit, function.start_byte()) {
            continue;
        }
        let mut bindings = BTreeMap::new();
        for (index, statement) in named(body).enumerate() {
            if let Some(binding) = binding(statement, text, index) {
                bindings.insert(&text[binding.name.byte_range()], binding);
                continue;
            }
            let Some(guard) = guarded_return(statement, text) else {
                continue;
            };
            let Some(binding) = bindings.get(&text[guard.tested.byte_range()]) else {
                continue;
            };
            let ret = guard.statement;
            let expression = guard.expression;
            if !in_entry(unit, ret.start_byte()) {
                continue;
            }
            let outcome = (|| {
                let call = lookup
                    .resolve_call_node(binding.call)
                    .map_err(lookup_reason)?;
                if !registry
                    .classify(&call)
                    .is_some_and(|model| model.contract == Contract::Expected)
                {
                    return Ok(None);
                }

                let outward_type = lookup
                    .function_result(function)
                    .map_err(|_| "unresolved_return_contract")?;
                let conversion = if standard_contract(&outward_type) == Some(Contract::Optional) {
                    match expression.kind() {
                        "initializer_list" => {}
                        "qualified_identifier" => {
                            if binding.index + 1 != index {
                                return Err("unsupported_local_flow");
                            }
                            lookup
                                .resolve_nullopt(expression, binding.call)
                                .map_err(|_| "unresolved_return_contract")?;
                        }
                        _ => return Ok(None),
                    }
                    "The return constructs an empty optional.".to_owned()
                } else if let Some(value) = status_literal(expression, text, &outward_type) {
                    let signature = lookup
                        .function_signature(function, outward_type.clone())
                        .map_err(|_| "unresolved_return_contract")?;
                    let Some(model) = registry.classify_signature(&signature) else {
                        return Err("unresolved_return_contract");
                    };
                    let Contract::Status { success } = model.contract else {
                        return Ok(None);
                    };
                    if value == success {
                        return Ok(None);
                    }
                    let status = match expression.kind() {
                        "true" => "true".to_owned(),
                        "false" => "false".to_owned(),
                        _ => value.to_string(),
                    };
                    format!(
                        "The return emits a generic failure status ({status}) under the configured success value {success}."
                    )
                } else {
                    return Ok(None);
                };

                // Adjacent statements let us follow the binding without modeling
                // aliasing, unknown calls, writes, or recovery.
                if binding.index + 1 != index {
                    return Err("unsupported_local_flow");
                }
                if !guard.member && lookup.may_overload_negation(body, guard.condition, &call) {
                    return Err("unsupported_failure_guard");
                }
                let span = |node: Node<'_>| {
                    unit.origin(node.byte_range())
                        .and_then(|origin| origin.spelling)
                        .filter(|span| span.path.as_ref() == unit.entry)
                        .ok_or("unmapped_semantic_origin")
                };
                Ok(Some(Loss {
                    binding: span(binding.name)?,
                    guard: span(guard.condition)?,
                    call,
                    outward_type,
                    conversion,
                }))
            })();
            let outcome = match outcome {
                Ok(None) => continue,
                Ok(Some(loss)) => Ok(loss),
                Err(reason) => Err(reason),
            };
            let spelling = |bytes| {
                unit.origin(bytes)
                    .and_then(|origin| origin.spelling)
                    .filter(|span| span.path.as_ref() == unit.entry)
            };
            if let Some(primary) = spelling(ret.byte_range()) {
                observations.push(Observation { primary, outcome });
            } else if let Some(primary) =
                spelling(ret.start_byte()..ret.start_byte() + "return".len())
            {
                observations.push(Observation {
                    primary,
                    outcome: Err(outcome.err().unwrap_or("unmapped_semantic_origin")),
                });
            }
        }
    }
    observations
}

fn field<'tree>(node: Node<'tree>, name: &str) -> Option<Node<'tree>> {
    node.child_by_field_name(name)
}

fn named(node: Node<'_>) -> impl Iterator<Item = Node<'_>> {
    children(node).filter(|child| child.is_named() && child.kind() != "comment")
}

fn in_entry(unit: &TranslationUnit, start: usize) -> bool {
    unit.origin(start..start + 1)
        .and_then(|origin| origin.spelling)
        .is_some_and(|span| span.path.as_ref() == unit.entry)
}

fn binding<'tree>(node: Node<'tree>, text: &str, index: usize) -> Option<Binding<'tree>> {
    if node.kind() != "declaration" || node.has_error() {
        return None;
    }
    let ty = field(node, "type")?;
    let decl = field(node, "declarator")?;
    if &text[ty.byte_range()] != "auto"
        || decl.kind() != "init_declarator"
        || named(node).any(|part| {
            part != ty
                && part != decl
                && !(part.kind() == "type_qualifier" && &text[part.byte_range()] == "const")
        })
    {
        return None;
    }
    let name = field(decl, "declarator")?;
    let call = unparenthesize(field(decl, "value")?);
    (name.kind() == "identifier"
        && plain_identifier(&text[name.byte_range()])
        && call.kind() == "call_expression")
        .then_some(Binding { name, call, index })
}

fn unparenthesize(mut node: Node<'_>) -> Node<'_> {
    while node.kind() == "parenthesized_expression" {
        let Some(inner) = named(node).next() else {
            break;
        };
        node = inner;
    }
    node
}

fn guarded_return<'tree>(node: Node<'tree>, text: &str) -> Option<GuardedReturn<'tree>> {
    if node.kind() != "if_statement"
        || node.has_error()
        || children(node).any(|token| matches!(token.kind(), "constexpr" | "consteval"))
    {
        return None;
    }
    let condition = field(node, "condition")?;
    let value = field(condition, "value")?;
    if !named(condition).eq([value]) {
        return None;
    }
    let guard = unparenthesize(value);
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
    if name.kind() != "identifier" {
        return None;
    }
    let mut ret = field(node, "consequence")?;
    if ret.kind() == "compound_statement" {
        let mut statements = named(ret);
        ret = statements.next()?;
        if statements.next().is_some() {
            return None;
        }
    }
    if ret.kind() != "return_statement" {
        return None;
    }
    let expression = unparenthesize(named(ret).next()?);
    let supported = match expression.kind() {
        "initializer_list" => named(expression).next().is_none(),
        "qualified_identifier" => spells_standard_nullopt(expression, text),
        "number_literal" | "unary_expression" | "true" | "false" => true,
        _ => false,
    };
    supported.then_some(GuardedReturn {
        condition,
        tested: name,
        member,
        statement: ret,
        expression,
    })
}

fn status_literal(node: Node<'_>, text: &str, result: &str) -> Option<i32> {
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

fn lookup_reason(reason: Unresolved) -> &'static str {
    match reason {
        Unresolved::NoCandidate => "no_call_candidate",
        Unresolved::Candidates(_) => "unresolved_overload",
        Unresolved::UnmappedOrigin => "unmapped_semantic_origin",
        _ => "unsupported_call_lookup",
    }
}
