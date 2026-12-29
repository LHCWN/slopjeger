use super::local::{
    binding, call_witnesses, condition, empty_list, field, known_truth, lookup_reason, named,
    negated_binding, returned, signature_evidence, sole_statement, status_literal, straight_line,
    success_value, unparenthesize, Context, Details, Observation, Witness,
};
use crate::frontend::lookup::SelectedCall;
use crate::models::Contract;
use std::collections::BTreeMap;
use tree_sitter::Node;

pub(super) fn failure_as_success(context: &Context<'_, '_>) -> Vec<Observation> {
    let text = context.unit.text();
    let mut observations = Vec::new();
    for (function, body) in context.functions() {
        let outward = std::cell::OnceCell::new();
        let mut bindings = BTreeMap::new();
        for (index, statement) in straight_line(body, text).enumerate() {
            if let Some(bound) = binding(statement, text, index) {
                bindings.insert(&text[bound.name.byte_range()], bound);
                continue;
            }
            if statement.kind() == "try_statement" {
                let Some(try_body) = field(statement, "body")
                    .filter(|body| !statement.has_error() && named(*body).next().is_some())
                else {
                    continue;
                };
                let Some(effect) = first_try_effect(try_body, text) else {
                    continue;
                };
                let thrown = explicit_throw_type(context, body, statement, effect);
                let mut uncertain_dispatch = matches!(thrown.as_ref(), Some(ThrownType::Unknown));
                for catch in named(statement).filter(|node| node.kind() == "catch_clause") {
                    let compatibility = thrown
                        .as_ref()
                        .map(|ty| catch_match(context, body, statement, catch, ty));
                    if compatibility == Some(CatchMatch::Incompatible) {
                        continue;
                    }
                    uncertain_dispatch |= compatibility == Some(CatchMatch::Unknown);
                    if let Some(mut found) =
                        catch_success(context, function, effect, catch, &outward)
                    {
                        if uncertain_dispatch && found.outcome.is_ok() {
                            found.outcome = Err("unsupported_local_flow");
                        }
                        observations.push(found);
                    }
                    if compatibility == Some(CatchMatch::Matches) {
                        break;
                    }
                }
                continue;
            }
            let Some((guard, predicate)) = condition(statement) else {
                continue;
            };
            let Some(test) = FailureTest::parse(predicate, text) else {
                continue;
            };
            let Some(bound) = bindings.get(&text[test.name().byte_range()]) else {
                continue;
            };
            let Some(branch) = field(statement, "consequence") else {
                continue;
            };
            let Some((ret, calls)) = branch_return(context, branch) else {
                continue;
            };
            let Some(value) = returned(ret).filter(|value| success_candidate(*value)) else {
                continue;
            };
            let outcome = (|| {
                let call = context
                    .lookup
                    .resolve_call_node(bound.call)
                    .map_err(lookup_reason)?;
                if !test.establishes_failure(context, body, guard, &call)? {
                    return Ok(None);
                }
                let Some(contract_evidence) = success_contract(context, function, value, &outward)?
                else {
                    return Ok(None);
                };
                let Some(logging) = logging_evidence(context, &calls)? else {
                    return Ok(None);
                };
                if bound.index + 1 != index {
                    return Err("unsupported_local_flow");
                }
                let mut related = vec![
                    context.witness(bound.name, "binding")?,
                    context.witness(guard, "failure_guard")?,
                ];
                related.extend(call_witnesses(&call));
                related.extend(logging);
                Ok(Some(Details {
                    evidence: vec![
                        signature_evidence(&call),
                        "The guard selects a failure of the bound result.".to_owned(),
                        contract_evidence,
                    ],
                    related,
                }))
            })();
            observations.extend(at_candidate(context, ret, outcome));
        }
    }
    observations
}

type Outward = Result<(String, Option<Contract>), &'static str>;

fn success_contract(
    context: &Context<'_, '_>,
    function: Node<'_>,
    value: Node<'_>,
    outward: &std::cell::OnceCell<Outward>,
) -> Result<Option<String>, &'static str> {
    let (result, model) = outward
        .get_or_init(|| context.outward(function))
        .as_ref()
        .map_err(|reason| *reason)?;
    match model {
        Some(contract) if success_value(value, context.unit.text(), result, *contract) => Ok(Some(
            format!("The return produces success under the {result} contract."),
        )),
        None if status_literal(value, context.unit.text(), result).is_some() => {
            Err("unresolved_return_contract")
        }
        _ => Ok(None),
    }
}

fn success_candidate(value: Node<'_>) -> bool {
    empty_list(value)
        || matches!(
            value.kind(),
            "true" | "false" | "number_literal" | "unary_expression"
        )
}

fn catch_success(
    context: &Context<'_, '_>,
    function: Node<'_>,
    effect: Node<'_>,
    catch: Node<'_>,
    outward: &std::cell::OnceCell<Outward>,
) -> Option<Observation> {
    let (ret, calls) = branch_return(context, field(catch, "body")?)?;
    let value = returned(ret).filter(|value| success_candidate(*value))?;
    let outcome = (|| {
        if outward
            .get_or_init(|| context.outward(function))
            .as_ref()
            .is_ok_and(|(result, _)| nonthrowing_return(effect, result, context.unit.text()))
        {
            return Ok(None);
        }
        let Some(contract_evidence) = success_contract(context, function, value, outward)? else {
            return Ok(None);
        };
        let Some(mut logging) = logging_evidence(context, &calls)? else {
            return Ok(None);
        };
        let mut related =
            vec![context.witness(field(catch, "parameters").unwrap_or(catch), "catch_handler")?];
        let steps = if logging.is_empty() {
            "The catch handler immediately returns success."
        } else {
            "The catch handler logs through a configured logging function before returning success."
        };
        related.append(&mut logging);
        Ok(Some(Details {
            evidence: vec![steps.to_owned(), contract_evidence],
            related,
        }))
    })();
    at_candidate(context, ret, outcome)
}

fn branch_return<'tree>(
    context: &Context<'_, '_>,
    branch: Node<'tree>,
) -> Option<(Node<'tree>, Vec<Node<'tree>>)> {
    if branch.kind() != "compound_statement" {
        return returned(branch).map(|_| (branch, Vec::new()));
    }
    let mut statements: Vec<_> = named(branch).collect();
    let ret = statements.pop()?;
    returned(ret)?;
    let calls = statements
        .into_iter()
        .map(|statement| {
            if statement.kind() != "expression_statement" {
                return None;
            }
            let expression = unparenthesize(named(statement).next()?);
            let name = context.lookup.absolute_nullary_name(expression)?;
            context
                .registry
                .is_configured_logger(&name)
                .then_some(expression)
        })
        .collect::<Option<_>>()?;
    Some((ret, calls))
}

/// A call that supplies no explicit arguments can still evaluate default
/// arguments. Only a selected declaration with no parameters proves logging alone.
fn logging_evidence(
    context: &Context<'_, '_>,
    calls: &[Node<'_>],
) -> Result<Option<Vec<Witness>>, &'static str> {
    let mut evidence = Vec::new();
    for &expression in calls {
        let call = context
            .lookup
            .resolve_absolute_nullary(expression)
            .map_err(lookup_reason)?;
        if !call.declaration.signature.parameters.is_empty()
            || !context
                .registry
                .classify(&call)
                .is_some_and(|model| model.contract == Contract::Logging)
        {
            return Ok(None);
        }
        evidence.push(Witness::new(call.origin, "logging_call"));
        evidence.push(Witness::new(
            call.declaration.origin,
            "selected_declaration",
        ));
    }
    Ok(Some(evidence))
}

/// Walk only paths with known literal conditions and no earlier effects.
/// Return the first statement whose effect can matter to a catch handler.
fn first_try_effect<'tree>(body: Node<'tree>, text: &str) -> Option<Node<'tree>> {
    let mut pending = vec![body];
    while let Some(statement) = pending.pop() {
        match statement.kind() {
            "compound_statement" => {
                let statements: Vec<_> = named(statement).collect();
                pending.extend(statements.into_iter().rev());
            }
            "if_statement" => {
                let Some((_, predicate)) = condition(statement) else {
                    return Some(statement);
                };
                match known_truth(predicate, text) {
                    Some(true) => pending.extend(field(statement, "consequence")),
                    Some(false) => pending.extend(
                        field(statement, "alternative").and_then(|branch| named(branch).next()),
                    ),
                    None => return Some(statement),
                }
            }
            "empty_statement" => {}
            "expression_statement"
                if named(statement)
                    .next()
                    .is_none_or(|value| known_truth(unparenthesize(value), text).is_some()) => {}
            _ => return Some(statement),
        }
    }
    None
}

fn nonthrowing_return(statement: Node<'_>, result: &str, text: &str) -> bool {
    matches!(
        result.strip_suffix(" const").unwrap_or(result),
        "bool" | "int" | "char"
    ) && returned(statement)
        .is_some_and(|value| empty_list(value) || known_truth(value, text).is_some())
}

enum ThrownType {
    Scalar(&'static str),
    EmptyRecord(String),
    Unknown,
}

/// A literal or empty record construction can only throw its resolved type.
/// Other expressions can throw while computing the exception object.
fn explicit_throw_type(
    context: &Context<'_, '_>,
    body: Node<'_>,
    statement: Node<'_>,
    site: Node<'_>,
) -> Option<ThrownType> {
    if site.kind() != "throw_statement" || site.has_error() {
        return None;
    }
    let Some(operand) = named(site).next().map(unparenthesize) else {
        return Some(ThrownType::Unknown);
    };
    let text = context.unit.text();
    Some(match operand.kind() {
        "true" | "false" => ThrownType::Scalar("bool"),
        // The positive magnitude of INT_MIN is not guaranteed to have type int.
        _ if status_literal(operand, text, "int").is_some_and(|value| value != i32::MIN) => {
            ThrownType::Scalar("int")
        }
        "compound_literal_expression" if field(operand, "value").is_some_and(empty_list) => {
            field(operand, "type")
                .and_then(|ty| {
                    context
                        .lookup
                        .resolve_local_record(body, statement, ty, true)
                        .ok()
                })
                .map_or(ThrownType::Unknown, ThrownType::EmptyRecord)
        }
        _ => ThrownType::Unknown,
    })
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum CatchMatch {
    Matches,
    Incompatible,
    Unknown,
}

fn catch_match(
    context: &Context<'_, '_>,
    body: Node<'_>,
    statement: Node<'_>,
    catch: Node<'_>,
    thrown: &ThrownType,
) -> CatchMatch {
    let Some(parameters) = field(catch, "parameters") else {
        return CatchMatch::Unknown;
    };
    let Some(parameter) = named(parameters).next() else {
        return if super::children(parameters).any(|token| token.kind() == "...") {
            CatchMatch::Matches
        } else {
            CatchMatch::Unknown
        };
    };
    if matches!(thrown, ThrownType::Unknown) {
        return CatchMatch::Unknown;
    }
    if parameter.kind() != "parameter_declaration"
        || field(parameter, "declarator").is_some_and(|decl| {
            !matches!(
                decl.kind(),
                "identifier" | "abstract_reference_declarator" | "reference_declarator"
            ) || named(decl).any(|child| child.kind() != "identifier")
                || super::children(decl).any(|child| child.kind() == "&&")
        })
    {
        return CatchMatch::Unknown;
    }
    let Some(ty) = field(parameter, "type") else {
        return CatchMatch::Unknown;
    };
    if ty.kind() == "primitive_type" {
        if matches!(thrown, ThrownType::Scalar(name) if &context.unit.text()[ty.byte_range()] == *name)
        {
            CatchMatch::Matches
        } else {
            CatchMatch::Incompatible
        }
    } else {
        match context
            .lookup
            .resolve_local_record(body, statement, ty, false)
        {
            Ok(handler) if matches!(thrown, ThrownType::EmptyRecord(name) if *name == handler) => {
                CatchMatch::Matches
            }
            Ok(_) => CatchMatch::Incompatible,
            Err(_) => CatchMatch::Unknown,
        }
    }
}

enum FailureTest<'tree> {
    Negative {
        name: Node<'tree>,
        member: bool,
    },
    Comparison {
        name: Node<'tree>,
        op: Node<'tree>,
        literal: Node<'tree>,
    },
}

impl<'tree> FailureTest<'tree> {
    fn parse(value: Node<'tree>, text: &str) -> Option<Self> {
        if let Some((name, member)) = negated_binding(value, text) {
            return Some(Self::Negative { name, member });
        }
        let op = field(value, "operator")?;
        if value.kind() != "binary_expression" || !matches!(op.kind(), "==" | "!=" | "not_eq") {
            return None;
        }
        let left = unparenthesize(field(value, "left")?);
        let right = unparenthesize(field(value, "right")?);
        for (name, literal) in [(left, right), (right, left)] {
            if name.kind() == "identifier"
                && (status_literal(literal, text, "int").is_some()
                    || status_literal(literal, text, "bool").is_some())
            {
                return Some(Self::Comparison { name, op, literal });
            }
        }
        None
    }

    fn name(&self) -> Node<'tree> {
        match *self {
            Self::Negative { name, .. } | Self::Comparison { name, .. } => name,
        }
    }

    fn establishes_failure(
        &self,
        context: &Context<'_, '_>,
        body: Node<'_>,
        guard: Node<'_>,
        call: &SelectedCall,
    ) -> Result<bool, &'static str> {
        let Some(model) = context.registry.classify(call) else {
            return Ok(false);
        };
        match (self, model.contract) {
            (Self::Negative { member, .. }, Contract::Expected) => {
                if !member && context.lookup.may_overload_negation(body, guard, call) {
                    return Err("unsupported_failure_guard");
                }
                Ok(true)
            }
            (Self::Negative { member: false, .. }, Contract::Status { success }) => {
                Ok(success != 0)
            }
            (Self::Comparison { op, literal, .. }, Contract::Status { success }) => {
                let text = context.unit.text();
                let value = status_literal(*literal, text, &call.declaration.signature.result);
                Ok(value.is_some_and(|value| (op.kind() == "==") == (value != success)))
            }
            _ => Ok(false),
        }
    }
}

pub(super) fn mixed_domain_channels(context: &Context<'_, '_>) -> Vec<Observation> {
    if !context.registry.has_domain_exceptions() {
        return Vec::new();
    }
    let mut observations = Vec::new();
    let text = context.unit.text();
    for (function, body) in context.functions() {
        let Ok(name) = context.lookup.function_name(function) else {
            continue;
        };
        if context.registry.is_exception_boundary(name) {
            continue;
        }
        let sites = channel_sites(body, text);
        let throws: Vec<_> = sites
            .iter()
            .filter_map(|&(statement, site)| {
                Some((site, domain_exception(context, body, statement, site)?))
            })
            .collect();
        if throws.is_empty() {
            continue;
        }

        let outward = context.outward(function);
        let mut failure_return = None;
        for (statement, site) in sites {
            let Some(value) = returned(site) else {
                continue;
            };
            let recognized = match &outward {
                Ok((result, Some(Contract::Status { success }))) => {
                    Ok(status_literal(value, text, result).is_some_and(|value| value != *success))
                }
                Ok((_, Some(Contract::Expected))) => {
                    unexpected_return(context, body, statement, value)
                }
                Ok((result, None)) if status_literal(value, text, result).is_some() => {
                    Err("unresolved_return_contract")
                }
                Err(reason)
                    if known_truth(value, text).is_some()
                        || unexpected_return(context, body, statement, value).unwrap_or(false) =>
                {
                    Err(*reason)
                }
                _ => Ok(false),
            };
            match recognized {
                Ok(true) => {
                    failure_return = Some(site);
                    break;
                }
                Ok(false) => {}
                Err(reason) => observations.extend(context.at(site, Err(reason))),
            }
        }
        let (Some(failure_return), Ok((result, _))) = (failure_return, outward) else {
            continue;
        };
        for (site, exception) in throws {
            let outcome = exception.and_then(|exception| {
                Ok(Details {
                    evidence: vec![
                        format!(
                            "The throw constructs the configured domain exception {exception}."
                        ),
                        format!("A separate return signals failure under the {result} contract."),
                    ],
                    related: vec![context.witness(failure_return, "error_return")?],
                })
            });
            observations.extend(context.at(site, outcome));
        }
    }
    observations
}

fn domain_exception(
    context: &Context<'_, '_>,
    body: Node<'_>,
    statement: Node<'_>,
    site: Node<'_>,
) -> Option<Result<String, &'static str>> {
    if site.kind() != "throw_statement" || site.has_error() {
        return None;
    }
    let operand = named(site).next().map(unparenthesize)?;
    if operand.kind() != "compound_literal_expression" {
        return None;
    }
    let ty = field(operand, "type")?;
    match context
        .lookup
        .resolve_local_record(body, statement, ty, false)
    {
        Ok(name) if context.registry.is_domain_exception(&name) => Some(Ok(name)),
        Err(_)
            if context.registry.is_domain_exception(
                context.unit.text()[ty.byte_range()].trim_start_matches("::"),
            ) =>
        {
            Some(Err("unresolved_domain_exception"))
        }
        _ => None,
    }
}

/// Throws in try blocks may be handled locally. Only direct outer statements
/// and single-statement branches can supply an escaping throw or an error return.
fn channel_sites<'tree>(body: Node<'tree>, text: &str) -> Vec<(Node<'tree>, Node<'tree>)> {
    let mut sites = Vec::new();
    for statement in straight_line(body, text) {
        if matches!(statement.kind(), "throw_statement" | "return_statement") {
            sites.push((statement, statement));
        } else if let Some((_, predicate)) = condition(statement) {
            let branches = [
                field(statement, "consequence")
                    .filter(|_| known_truth(predicate, text) != Some(false)),
                field(statement, "alternative")
                    .and_then(|else_clause| named(else_clause).next())
                    .filter(|_| known_truth(predicate, text) != Some(true)),
            ];
            sites.extend(
                branches
                    .into_iter()
                    .flatten()
                    .filter_map(sole_statement)
                    .filter(|node| matches!(node.kind(), "throw_statement" | "return_statement"))
                    .map(|node| (statement, node)),
            );
        }
    }
    sites
}

fn unexpected_return(
    context: &Context<'_, '_>,
    body: Node<'_>,
    statement: Node<'_>,
    value: Node<'_>,
) -> Result<bool, &'static str> {
    let name = match value.kind() {
        "call_expression" => field(value, "function"),
        "compound_literal_expression" => field(value, "type"),
        _ => None,
    };
    let Some(name) = name.filter(|name| name.kind() == "qualified_identifier") else {
        return Ok(false);
    };
    context
        .lookup
        .resolves_standard_unexpected(body, statement, name)
        .map_err(|_| "unresolved_return_contract")
}

fn at_candidate(
    context: &Context<'_, '_>,
    node: Node<'_>,
    outcome: Result<Option<Details>, &'static str>,
) -> Option<Observation> {
    match outcome {
        Ok(Some(details)) => context.at(node, Ok(details)),
        Err(reason) => context.at(node, Err(reason)),
        Ok(None) => None,
    }
}
