use super::local::{
    binding, condition, field, named, sole_statement, unparenthesize, Context, Details, Observation,
};
use crate::models::containers::{Container, IteratorEffect, IteratorPosition};
use std::collections::BTreeMap;
use tree_sitter::Node;

struct Owner<'source, 'tree> {
    model: Container<'source>,
    declaration: Node<'tree>,
    nonempty_initializer: bool,
}

struct MemberCall<'source, 'tree> {
    receiver: &'source str,
    method: &'source str,
    arguments: Vec<Node<'tree>>,
}

pub(super) fn observe(context: &Context<'_, '_>) -> Vec<Observation> {
    let source = context.unit.text();
    let mut findings = Vec::new();
    for (function, body) in context.functions() {
        let Some(parameters) = field(function, "declarator")
            .filter(|decl| {
                field(*decl, "declarator").is_some_and(|name| name.kind() == "identifier")
            })
            .and_then(|decl| field(decl, "parameters"))
        else {
            continue;
        };
        let mut owners: BTreeMap<_, _> = named(parameters)
            .filter_map(|param| owner(context, body, param))
            .collect();
        let statements: Vec<_> = named(body).collect();
        for (index, &statement) in statements.iter().enumerate() {
            if let Some((name, owner)) = owner(context, body, statement) {
                owners.insert(name, owner);
                continue;
            }
            let Some(iterator) = binding(statement, source, index) else {
                continue;
            };
            let Some(acquisition) = member_call(iterator.call, source) else {
                continue;
            };
            let Some(owner) = owners.get(acquisition.receiver) else {
                continue;
            };
            if !acquisition.arguments.iter().copied().all(literal) {
                continue;
            }
            let nonempty = owner.nonempty_initializer
                && index
                    .checked_sub(1)
                    .is_some_and(|previous| statements[previous] == owner.declaration);
            let Some(position) =
                owner
                    .model
                    .acquire(acquisition.method, acquisition.arguments.len(), nonempty)
            else {
                continue;
            };
            let name = &source[iterator.name.byte_range()];
            if let Some((use_site, invalidation, guarantee)) = trace(
                &statements[index + 1..],
                owner.model,
                acquisition.receiver,
                name,
                position,
                source,
            ) {
                // An omitted directive or macro expansion between the sites can hide an assignment.
                let span = statement.start_byte()..use_site.end_byte();
                if !context.unit.origin(span).is_some_and(|origin| {
                    origin.expansion.is_none()
                        && origin
                            .spelling
                            .is_some_and(|span| span.path.as_ref() == context.unit.entry)
                }) {
                    continue;
                }
                let (Ok(acquisition), Ok(invalidation)) = (
                    context.witness(iterator.call, "iterator_acquisition"),
                    context.witness(invalidation, "invalidating_call"),
                ) else {
                    continue;
                };
                if let Some(finding) = context.at(
                    use_site,
                    Ok(Details {
                        evidence: vec![format!("For std::{}, {guarantee}", owner.model.name)],
                        related: vec![acquisition, invalidation],
                    }),
                ) {
                    findings.push(finding);
                }
            }
        }
    }
    findings
}

fn owner<'source, 'tree>(
    context: &Context<'_, 'source>,
    body: Node<'tree>,
    declaration: Node<'tree>,
) -> Option<(&'source str, Owner<'source, 'tree>)> {
    let source = context.unit.text();
    let ty = field(declaration, "type")?;
    let declarator = field(declaration, "declarator")?;
    if declaration.has_error() || !named(declaration).eq([ty, declarator]) {
        return None;
    }
    let origin = context.unit.origin(declaration.byte_range())?;
    if origin.expansion.is_some() || origin.spelling?.path.as_ref() != context.unit.entry {
        return None;
    }
    let (name, nonempty_initializer) = match (declaration.kind(), declarator.kind()) {
        ("parameter_declaration", "reference_declarator")
            if source[declarator.byte_range()].starts_with('&')
                && !source[declarator.byte_range()].starts_with("&&") =>
        {
            (named(declarator).next()?, false)
        }
        ("parameter_declaration" | "declaration", "identifier") => (declarator, false),
        ("declaration", "init_declarator") => {
            let value = field(declarator, "value")
                .filter(|value| value.kind() == "initializer_list" && literal(*value))?;
            (
                field(declarator, "declarator")?,
                named(value).next().is_some(),
            )
        }
        _ => return None,
    };
    if name.kind() != "identifier" {
        return None;
    }
    let (model, arguments) = context.lookup.modeled_container(ty, body)?;
    let arguments: Vec<_> = named(arguments).collect();
    if arguments.len() != model.written_type_parameters()
        || !arguments.iter().all(|arg| {
            arg.kind() == "type_descriptor"
                && field(*arg, "type").is_some_and(|ty| {
                    named(*arg).eq([ty])
                        && matches!(ty.kind(), "primitive_type" | "sized_type_specifier")
                        && &source[ty.byte_range()] != "void"
                })
        })
    {
        return None;
    }
    Some((
        &source[name.byte_range()],
        Owner {
            model,
            declaration,
            nonempty_initializer,
        },
    ))
}

fn trace<'tree>(
    statements: &[Node<'tree>],
    model: Container<'_>,
    receiver: &str,
    iterator: &str,
    mut position: IteratorPosition,
    source: &str,
) -> Option<(Node<'tree>, Node<'tree>, &'static str)> {
    // Track one written binding through a straight-line sequence. An unknown
    // statement may mutate the container or rebind the iterator by alias.
    let mut invalidation = None;
    for &statement in statements {
        if statement.has_error() {
            break;
        }
        if let Some((_, value)) = condition(statement) {
            if let Some((call, guarantee)) = invalidation {
                return evaluated_iterator_use(value, receiver, iterator, source)
                    .map(|site| (site, call, guarantee));
            }
            if position != IteratorPosition::End
                && compare_end(value, "==", receiver, iterator, source)
                && field(statement, "alternative").is_none()
                && field(statement, "consequence")
                    .and_then(sole_statement)
                    .is_some_and(|node| node.kind() == "return_statement")
            {
                position = IteratorPosition::Element;
                continue;
            }
            break;
        }
        let expression = match statement.kind() {
            "expression_statement" | "return_statement" => named(statement).next(),
            "declaration" => field(statement, "declarator").and_then(|decl| field(decl, "value")),
            _ => None,
        }
        .map(unparenthesize)?;
        if let Some((call, guarantee)) = invalidation {
            if let Some(site) = evaluated_iterator_use(expression, receiver, iterator, source) {
                return Some((site, call, guarantee));
            }
        }
        if statement.kind() != "expression_statement" {
            break;
        }
        let call = member_call(expression, source)?;
        if call.receiver != receiver {
            break;
        }
        let effect = model.iterator_effect(call.method, call.arguments.len())?;
        let erases_iterator = matches!(effect, IteratorEffect::ErasesArgument);
        let iterator_argument = call.arguments.first().copied().filter(|argument| {
            (erases_iterator || model.takes_iterator_position(call.method, call.arguments.len()))
                && is_name(*argument, iterator, source)
        });
        if (erases_iterator && iterator_argument.is_none())
            || !call.arguments[usize::from(iterator_argument.is_some())..]
                .iter()
                .copied()
                .all(literal)
        {
            break;
        }
        if let Some((prior, guarantee)) = invalidation {
            if let Some(argument) = iterator_argument {
                return Some((argument, prior, guarantee));
            }
            continue;
        }
        if erases_iterator && position == IteratorPosition::End {
            break;
        }
        let guarantee = match effect {
            IteratorEffect::Preserves => continue,
            IteratorEffect::ErasesArgument => "erase invalidates the iterator to the erased element.",
            IteratorEffect::InvalidatesAll => "this operation invalidates the previous iterators.",
            IteratorEffect::InvalidatesOnSingleInsert
                if iterator_argument.is_some()
                    && call.arguments.get(1).copied().is_some_and(scalar_literal) =>
            {
                "inserting one deque element invalidates the previous iterators."
            }
            IteratorEffect::ClearsElements if position == IteratorPosition::Element => "this operation invalidates iterators to the removed elements.",
            IteratorEffect::InvalidatesEndOrAll if position == IteratorPosition::End => "appending invalidates the previous past-the-end iterator even without reallocation.",
            _ => break,
        };
        invalidation = Some((expression, guarantee));
    }
    None
}

fn member_call<'source, 'tree>(
    node: Node<'tree>,
    source: &'source str,
) -> Option<MemberCall<'source, 'tree>> {
    let access = field(node, "function")?;
    if node.kind() != "call_expression"
        || access.kind() != "field_expression"
        || field(access, "operator")?.kind() != "."
    {
        return None;
    }
    let receiver = field(access, "argument").filter(|arg| arg.kind() == "identifier")?;
    let method = field(access, "field").filter(|name| name.kind() == "field_identifier")?;
    Some(MemberCall {
        receiver: &source[receiver.byte_range()],
        method: &source[method.byte_range()],
        arguments: named(field(node, "arguments")?).collect(),
    })
}

fn iterator_use(node: Node<'_>, receiver: &str, iterator: &str, source: &str) -> bool {
    match node.kind() {
        "pointer_expression" | "field_expression" | "update_expression" => {
            field(node, "operator").is_some_and(|op| matches!(op.kind(), "*" | "->" | "++" | "--"))
                && field(node, "argument").is_some_and(|arg| is_name(arg, iterator, source))
        }
        "binary_expression" => ["==", "!="]
            .iter()
            .any(|op| compare_end(node, op, receiver, iterator, source)),
        _ => false,
    }
}

fn evaluated_iterator_use<'tree>(
    expression: Node<'tree>,
    receiver: &str,
    iterator: &str,
    source: &str,
) -> Option<Node<'tree>> {
    let mut pending = vec![(expression, true)];
    let mut first: Option<Node<'tree>> = None;
    while let Some((node, evaluated)) = pending.pop() {
        if iterator_use(node, receiver, iterator, source) {
            if evaluated && first.is_none_or(|site| node.start_byte() < site.start_byte()) {
                first = Some(node);
            }
            continue;
        }
        let required = match node.kind() {
            "sizeof_expression"
            | "alignof_expression"
            | "decltype"
            | "noexcept"
            | "requires_expression"
            | "template_argument_list"
            | "type_descriptor" => continue,
            "call_expression"
                if field(node, "function").is_some_and(|function| {
                    matches!(&source[function.byte_range()], "noexcept" | "typeid")
                }) =>
            {
                continue;
            }
            // A bare binding can be reassigned or passed by reference. A
            // nested scope can capture or shadow it.
            "identifier" if &source[node.byte_range()] == iterator => return None,
            "lambda_expression" | "compound_statement" | "generic_expression" => return None,
            "conditional_expression" => field(node, "condition"),
            "binary_expression"
                if field(node, "operator")
                    .is_some_and(|op| matches!(op.kind(), "&&" | "||" | "and" | "or")) =>
            {
                field(node, "left")
            }
            _ => None,
        };
        pending.extend(named(node).map(|child| {
            (
                child,
                evaluated && required.is_none_or(|required| child == required),
            )
        }));
    }
    first
}

fn compare_end(
    node: Node<'_>,
    operator: &str,
    receiver: &str,
    iterator: &str,
    source: &str,
) -> bool {
    if node.kind() != "binary_expression"
        || field(node, "operator").is_none_or(|op| op.kind() != operator)
    {
        return false;
    }
    let (Some(left), Some(right)) = (field(node, "left"), field(node, "right")) else {
        return false;
    };
    [(left, right), (right, left)]
        .into_iter()
        .any(|(candidate, end)| {
            is_name(candidate, iterator, source)
                && member_call(unparenthesize(end), source).is_some_and(|call| {
                    call.receiver == receiver
                        && matches!(call.method, "end" | "cend")
                        && call.arguments.is_empty()
                })
        })
}

fn is_name(node: Node<'_>, name: &str, source: &str) -> bool {
    let node = unparenthesize(node);
    node.kind() == "identifier" && &source[node.byte_range()] == name
}

fn literal(node: Node<'_>) -> bool {
    scalar_literal(node) || node.kind() == "initializer_list" && named(node).all(scalar_literal)
}

fn scalar_literal(node: Node<'_>) -> bool {
    matches!(
        node.kind(),
        "number_literal" | "char_literal" | "true" | "false"
    )
}
