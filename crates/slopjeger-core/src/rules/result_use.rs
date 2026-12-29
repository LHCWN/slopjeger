use super::children;
use super::local::{
    binding, call_witnesses, field, lookup_reason, named, returned, signature_evidence,
    status_literal, straight_line, success_value, unparenthesize, Context, Details, Observation,
    Witness,
};
use crate::models::Contract;
use tree_sitter::Node;

pub(super) fn ignored_result(context: &Context<'_, '_>) -> Vec<Observation> {
    let mut observations = Vec::new();
    let text = context.unit.text();
    for (_, body) in context.functions() {
        let mut previous = None;
        for (index, statement) in straight_line(body, text).enumerate() {
            let bound = previous.take();
            previous = binding(statement, text, index);
            if statement.kind() != "expression_statement" || statement.has_error() {
                continue;
            }
            let Some(expression) = named(statement).next().map(unparenthesize) else {
                continue;
            };
            let (call, primary, binding_name) = if discard_candidate(expression) {
                (expression, expression, None)
            } else if let Some(bound) = bound {
                if bound.constant
                    || !discard_candidate(bound.call)
                    || !overwrites(expression, bound.name, text)
                {
                    continue;
                }
                (bound.call, statement, Some(bound.name))
            } else {
                continue;
            };
            let outcome = (|| {
                let selected = context
                    .lookup
                    .resolve_discarded_call(call)
                    .map_err(lookup_reason)?;
                let model = context
                    .registry
                    .classify(&selected)
                    .map(|model| model.contract);
                let result = selected.declaration.signature.result.as_str();
                if binding_name.is_some()
                    && !matches!(
                        result.strip_suffix(" const").unwrap_or(result),
                        "int" | "bool" | "char"
                    )
                {
                    // Class assignment, including expected's payload assignment,
                    // can read the original value. By-value auto drops const.
                    return Ok(None);
                }
                let mut related = Vec::from(call_witnesses(&selected));
                if let Some(name) = binding_name {
                    related.push(context.witness(name, "binding")?);
                }
                let contract = if let Some(attribute) = &selected.nodiscard {
                    related.push(Witness::new(attribute.clone(), "nodiscard_attribute"));
                    "A visible redeclaration marks the selected function [[nodiscard]]."
                } else if matches!(model, Some(Contract::Expected | Contract::Status { .. })) {
                    "The selected function returns a modeled fallible result."
                } else {
                    return Ok(None);
                };
                let disposition = if binding_name.is_some() {
                    "The next statement overwrites the local without reading its original result."
                } else {
                    "The call is used as a standalone expression statement."
                };
                Ok(Some(Details {
                    evidence: vec![
                        signature_evidence(&selected),
                        contract.to_owned(),
                        disposition.to_owned(),
                    ],
                    related,
                }))
            })();
            match outcome {
                Ok(Some(details)) => observations.extend(context.at(primary, Ok(details))),
                Err(reason) => observations.extend(context.at(primary, Err(reason))),
                Ok(None) => {}
            }
        }
    }
    observations
}

fn qualified_call(node: Node<'_>) -> bool {
    node.kind() == "call_expression"
        && field(node, "function").is_some_and(|name| name.kind() == "qualified_identifier")
}

fn discard_candidate(node: Node<'_>) -> bool {
    qualified_call(node)
        || node.kind() == "call_expression"
            && field(node, "function").is_some_and(|name| name.kind() == "identifier")
            && field(node, "arguments").is_some_and(|args| named(args).next().is_none())
}

fn overwrites(expression: Node<'_>, binding: Node<'_>, text: &str) -> bool {
    if expression.kind() != "assignment_expression"
        || field(expression, "operator").is_none_or(|operator| operator.kind() != "=")
    {
        return false;
    }
    let (Some(left), Some(right)) = (field(expression, "left"), field(expression, "right")) else {
        return false;
    };
    let name = &text[binding.byte_range()];
    if left.kind() != "identifier" || &text[left.byte_range()] != name {
        return false;
    }
    let right = unparenthesize(right);
    if matches!(
        right.kind(),
        "true" | "false" | "number_literal" | "nullptr"
    ) {
        return true;
    }
    qualified_call(right)
        && field(right, "arguments").is_some_and(|arguments| {
            named(arguments)
                .all(|arg| arg.kind() == "identifier" && &text[arg.byte_range()] != name)
        })
        && field(right, "function").is_some_and(|callee| {
            !super::descendants(callee).any(|component| {
                matches!(
                    component.kind(),
                    "identifier" | "namespace_identifier" | "type_identifier"
                ) && &text[component.byte_range()] == name
            })
        })
}

pub(super) fn placeholder_success(context: &Context<'_, '_>) -> Vec<Observation> {
    if context.test_path {
        return Vec::new();
    }
    let mut observations = Vec::new();
    let text = context.unit.text();
    for (function, body) in context.functions() {
        let mut statements = named(body);
        let Some(ret) = statements.next() else {
            continue;
        };
        if statements.next().is_some() || context.lookup.function_name(function).is_err() {
            continue;
        }
        let Some(value) = returned(ret) else { continue };
        if super::descendants(body)
            .filter(|node| node.kind() == "comment")
            .any(|comment| intentional_body(&comment_text(&text[comment.byte_range()])))
        {
            continue;
        }
        let Some(marker) = children(body)
            .filter(|node| node.kind() == "comment" && node.start_byte() < ret.start_byte())
            .find_map(|comment| {
                is_stub_marker(&comment_text(&text[comment.byte_range()]))
                    .then(|| stub_witness(context, comment))
                    .flatten()
            })
        else {
            continue;
        };
        let outcome = (|| {
            let (result, model) = context.outward(function)?;
            let success = match model {
                Some(contract) => success_value(value, text, &result, contract),
                None if matches!(result.as_str(), "bool" | "bool const") => value.kind() == "true",
                None if status_literal(value, text, &result).is_some() => {
                    return Err("unresolved_return_contract")
                }
                _ => false,
            };
            if !success {
                return Ok(None);
            }
            Ok(Some(Details {
                evidence: vec![
                    "A standalone comment explicitly marks this implementation as unfinished."
                        .to_owned(),
                    format!("The entire executable body returns a success value of type {result}."),
                ],
                related: vec![marker],
            }))
        })();
        match outcome {
            Ok(Some(details)) => observations.extend(context.at(ret, Ok(details))),
            Err(reason) => observations.extend(context.at(ret, Err(reason))),
            Ok(None) => {}
        }
    }
    observations
}

fn comment_text(comment: &str) -> String {
    comment
        .trim_start_matches(['/', '*'])
        .trim_end_matches(['/', '*'])
        .trim()
        .to_ascii_lowercase()
}

fn intentional_body(text: &str) -> bool {
    ["mock", "fake", "example", "test double", "no-op"]
        .iter()
        .any(|marker| {
            text.strip_prefix(marker).is_some_and(|rest| {
                rest.starts_with(|ch: char| ch.is_whitespace() || ch == ':') || rest.is_empty()
            })
        })
}

fn is_stub_marker(text: &str) -> bool {
    let mut words = text
        .split(|ch: char| !ch.is_ascii_alphanumeric())
        .filter(|word| !word.is_empty());
    match words.next() {
        Some("stub") => true,
        Some("not") => words.next() == Some("implemented"),
        Some("todo" | "fixme") => {
            let mut words = words.peekable();
            words.peek().is_none()
                || words.any(|word| matches!(word, "implement" | "stub" | "unimplemented"))
        }
        _ => false,
    }
}

fn stub_witness(context: &Context<'_, '_>, comment: Node<'_>) -> Option<Witness> {
    let mut span = context.unit.origin(comment.byte_range())?.spelling?;
    if span.path.as_ref() != context.unit.entry {
        return None;
    }
    let text = context.unit.source(&span.path)?;
    if text.as_bytes().get(span.bytes.end - 1..span.bytes.end + 1) == Some(b"\r\n") {
        span.bytes.end -= 1;
    }
    let standalone = !text[span.bytes.clone()].contains('\n')
        && text[..span.bytes.start]
            .rsplit('\n')
            .next()
            .is_some_and(|line| line.trim().is_empty())
        && text[span.bytes.end..]
            .split('\n')
            .next()
            .is_some_and(|line| line.trim().is_empty());
    standalone.then(|| Witness::written(span, "stub_marker"))
}
