use super::{finding, policy::CLONES, role};
use crate::diagnostic::{Finding, Location};
use crate::frontend::lookup::{Lookup, Signature};
use crate::frontend::preprocess::TranslationUnit;
use std::collections::BTreeMap;
use tree_sitter::Node;

const MIN_STATEMENTS: usize = 3;
const MIN_TOKENS: usize = 16;
const MAX_WITNESSES: usize = 8;

#[derive(Debug)]
pub(super) struct Body {
    pub site: Location,
    pub bytes: Vec<u8>,
    pub name: String,
    pub stable: bool,
    pub recovered: bool,
}

pub(super) fn normalize<'tree>(
    body: Node<'tree>,
    parameters: &[Node<'tree>],
    signature: &Signature,
    unit: &TranslationUnit,
    lookup: &Lookup<'_>,
    site: Location,
) -> Option<Result<Body, Node<'tree>>> {
    let origin = unit.origin(body.byte_range())?;
    if body.has_error()
        || origin.expansion.is_some()
        || origin.spelling?.path.as_ref() != unit.entry
    {
        return None;
    }
    let source = unit.text();
    let mut bindings = BTreeMap::new();
    let mut tokens = Vec::new();
    let mut count = 0;
    let mut unresolved = None;
    token(&mut tokens, b"result", signature.result.as_bytes());
    for (parameter, ty) in parameters.iter().zip(&signature.parameters) {
        let name = parameter.child_by_field_name("declarator")?;
        if name.kind() != "identifier" || parameter.kind() != "parameter_declaration" {
            return None;
        }
        let index = bindings.len();
        if bindings
            .insert(&source[name.byte_range()], (index, name))
            .is_some()
        {
            return None;
        }
        token(&mut tokens, b"parameter", ty.as_bytes());
    }
    let mut statements = 0;
    for statement in body.named_children(&mut body.walk()) {
        match statement.kind() {
            "comment" => continue,
            "declaration" => {
                let ty = statement.child_by_field_name("type")?;
                let declarator = statement.child_by_field_name("declarator")?;
                if ty.kind() != "primitive_type"
                    || declarator.kind() != "init_declarator"
                    || statement
                        .named_children(&mut statement.walk())
                        .any(|child| {
                            child != ty && child != declarator && child.kind() != "comment"
                        })
                {
                    return None;
                }
                let name = declarator.child_by_field_name("declarator")?;
                if name.kind() != "identifier" {
                    return None;
                }
                let index = bindings.len();
                if bindings
                    .insert(&source[name.byte_range()], (index, name))
                    .is_some()
                {
                    return None;
                }
            }
            "expression_statement" | "return_statement" => {}
            _ => return None,
        }
        statements += 1;
        token(&mut tokens, b"statement", statement.kind().as_bytes());
        let mut pending = vec![(statement, false)];
        while let Some((node, callee)) = pending.pop() {
            if node.kind() == "comment" {
                continue;
            }
            if node.kind() == "qualified_identifier" && !callee {
                return None;
            }
            let function = node.child_by_field_name("function");
            pending.extend(
                (0..node.child_count())
                    .rev()
                    .filter_map(|index| node.child(index))
                    .map(|child| (child, callee || Some(child) == function)),
            );
            if node.kind() == "call_expression" && unresolved.is_none() {
                match lookup.clone_callee(node) {
                    Ok(target) => token(&mut tokens, b"call_target", target.as_bytes()),
                    Err(_) => unresolved = Some(node),
                }
            }
            if node.is_named()
                && node.child_count() > 0
                && !matches!(
                    node.kind(),
                    "declaration"
                        | "init_declarator"
                        | "expression_statement"
                        | "return_statement"
                        | "binary_expression"
                        | "unary_expression"
                        | "parenthesized_expression"
                        | "assignment_expression"
                        | "update_expression"
                        | "call_expression"
                        | "argument_list"
                        | "qualified_identifier"
                )
            {
                return None;
            }
            if node.child_count() != 0 {
                continue;
            }
            let spelling = &source[node.byte_range()];
            if node.kind() == "identifier" {
                if callee {
                    token(&mut tokens, b"external", spelling.as_bytes());
                } else {
                    let &(index, declaration) = bindings.get(spelling)?;
                    if node != declaration
                        && declaration.parent().is_some_and(|parent| {
                            parent.kind() == "init_declarator"
                                && parent.start_byte() <= node.start_byte()
                                && node.end_byte() <= parent.end_byte()
                        })
                    {
                        return None;
                    }
                    token(&mut tokens, b"binding", &(index as u64).to_le_bytes());
                }
            } else {
                token(&mut tokens, node.kind().as_bytes(), spelling.as_bytes());
            }
            count += 1;
        }
    }
    // A lookup failure affects coverage only after the body passes the shape
    // and size checks that make it a clone candidate.
    if statements < MIN_STATEMENTS || count < MIN_TOKENS {
        return None;
    }
    Some(match unresolved {
        Some(call) => Err(call),
        None => Ok(Body {
            site,
            bytes: tokens,
            name: signature.name.clone(),
            stable: false,
            recovered: false,
        }),
    })
}

fn token(output: &mut Vec<u8>, kind: &[u8], spelling: &[u8]) {
    output.extend_from_slice(&(kind.len() as u64).to_le_bytes());
    output.extend_from_slice(kind);
    output.extend_from_slice(&(spelling.len() as u64).to_le_bytes());
    output.extend_from_slice(spelling);
}

pub(super) fn groups<'a>(
    bodies: impl Iterator<Item = &'a Body>,
    fingerprint: impl Fn(&[u8]) -> String,
) -> Vec<Finding> {
    let mut buckets = BTreeMap::<_, BTreeMap<_, Vec<_>>>::new();
    for body in bodies {
        buckets
            .entry(fingerprint(&body.bytes))
            .or_default()
            .entry(body.bytes.as_slice())
            .or_default()
            .push(body);
    }
    let mut findings = Vec::new();
    for (hash, verified) in buckets {
        for bodies in verified.into_values() {
            let recovered = bodies.iter().any(|body| body.recovered);
            let mut sites: Vec<_> = bodies.into_iter().map(|body| &body.site).collect();
            sites.sort_unstable();
            sites.dedup();
            if sites.len() > 1 {
                findings.push(finding(
                    CLONES,
                    sites[0],
                    &hash,
                    vec![format!(
                        "{} definitions have identical normalized tokens.",
                        sites.len()
                    )],
                    sites[1..]
                        .iter()
                        .take(MAX_WITNESSES)
                        .map(|site| role(site, "clone_member"))
                        .collect(),
                    if recovered { "low" } else { "high" },
                ));
            }
        }
    }
    findings
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::source::Coordinates;

    #[test]
    fn hash_collisions_require_equal_normalized_bytes() {
        let body = |path: &str, bytes: &[u8]| Body {
            site: Location {
                path: path.to_owned(),
                range: Coordinates::new("x").range(0..1),
                role: None,
            },
            bytes: bytes.to_vec(),
            name: String::new(),
            stable: false,
            recovered: false,
        };
        let bodies = [
            body("a.cpp", b"one"),
            body("b.cpp", b"two"),
            body("c.cpp", b"two"),
        ];
        let findings = groups(bodies.iter(), |_| "constant".into());
        assert_eq!(findings.len(), 1);
        assert_eq!(findings[0].path, "b.cpp");
        assert_eq!(findings[0].related_locations[0].path, "c.cpp");
    }
}
