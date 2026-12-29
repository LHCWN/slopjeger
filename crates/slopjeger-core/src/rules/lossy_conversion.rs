use super::local::{
    binding, call_witnesses, condition, empty_list, field, in_entry, lookup_reason, named,
    negated_binding, returned, signature_evidence, sole_statement, status_literal, Context,
    Details, Observation, Witness,
};
use crate::frontend::lookup::spells_standard_nullopt;
use crate::models::{standard_contract, Contract};
use std::collections::BTreeMap;
use tree_sitter::Node;

struct GuardedReturn<'tree> {
    condition: Node<'tree>,
    tested: Node<'tree>,
    member: bool,
    statement: Node<'tree>,
    expression: Node<'tree>,
}

pub(super) fn observe(context: &Context<'_, '_>) -> Vec<Observation> {
    let Context {
        unit,
        lookup,
        registry,
        ..
    } = *context;
    let text = unit.text();
    let mut observations = Vec::new();

    for (function, body) in context.functions() {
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
                let mut related = vec![
                    Witness::written(span(binding.name)?, "binding"),
                    Witness::written(span(guard.condition)?, "failure_guard"),
                ];
                related.extend(call_witnesses(&call));
                Ok(Some(Details {
                    evidence: vec![
                        signature_evidence(&call),
                        "The guard tests the failure state of the bound expected result."
                            .to_owned(),
                        format!("The enclosing function returns {outward_type}."),
                        conversion,
                    ],
                    related,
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

fn guarded_return<'tree>(node: Node<'tree>, text: &str) -> Option<GuardedReturn<'tree>> {
    let (condition, guard) = condition(node)?;
    let (name, member) = negated_binding(guard, text)?;
    let ret = sole_statement(field(node, "consequence")?)?;
    let expression = returned(ret)?;
    let supported = match expression.kind() {
        "initializer_list" => empty_list(expression),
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
