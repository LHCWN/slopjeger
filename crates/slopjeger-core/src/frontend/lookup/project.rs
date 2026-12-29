use super::{
    children, declaration_end, enclosing_statement, field, function_declarator, identifier,
    parameters,
    scope::{declarator_id, one_declarator, Scopes},
    Lookup, Name, Result, Signature, Unresolved,
};
use crate::frontend::preprocess::Origin;
use tree_sitter::Node;

pub(crate) struct Function<'tree, 'source> {
    pub item: Node<'tree>,
    pub declarator: Node<'tree>,
    pub name_node: Node<'tree>,
    pub parameters: Option<Vec<Node<'tree>>>,
    pub namespace: Vec<&'source str>,
    pub name: String,
}

impl<'source> Lookup<'source> {
    pub(crate) fn project_functions(
        &self,
        keep_unsupported_definitions: bool,
    ) -> Vec<Function<'_, 'source>> {
        let source = self.unit.text();
        let mut functions = Vec::new();
        let mut pending = vec![(self.tree.root_node(), Vec::new())];
        while let Some((scope, namespace)) = pending.pop() {
            for mut item in children(scope) {
                if item.kind() == "namespace_definition" {
                    if let (Ok(name), Ok(body)) = (field(item, "name"), field(item, "body")) {
                        if let Ok(name) = identifier(name, source) {
                            // Inline namespaces change lookup in the enclosing scope.
                            if item
                                .child(0)
                                .is_some_and(|token| token.kind() == "namespace")
                            {
                                let mut inner = namespace.clone();
                                inner.push(name);
                                pending.push((body, inner));
                            }
                        }
                    }
                    continue;
                }
                let template = item.kind() == "template_declaration";
                if template && keep_unsupported_definitions {
                    let Some(definition) = children(item)
                        .into_iter()
                        .find(|child| child.kind() == "function_definition")
                    else {
                        continue;
                    };
                    item = definition;
                }
                let params = (!template)
                    .then(|| {
                        let (declarator, list) = function_declarator(item)?;
                        identifier(field(declarator, "declarator")?, source)?;
                        parameters(list, source)
                    })
                    .and_then(Result::ok);
                if params.is_none()
                    && !(keep_unsupported_definitions && item.kind() == "function_definition")
                {
                    continue;
                }
                let Ok(declarator) = one_declarator(item) else {
                    continue;
                };
                let Ok(Some(name_node)) = declarator_id(declarator) else {
                    continue;
                };
                let Ok(name) = Name::parse(name_node, source) else {
                    continue;
                };
                let qualified = if name.absolute || name.parts.len() > 1 {
                    // Out-of-line definitions contribute to family size. Their
                    // written signature is outside the current lookup subset.
                    let Ok(qualified) =
                        self.scopes()
                            .qualify(name, &namespace, name_node.start_byte())
                    else {
                        continue;
                    };
                    qualified
                } else {
                    namespace.iter().copied().chain(name.parts).collect()
                };
                functions.push(Function {
                    item,
                    declarator,
                    name_node,
                    parameters: params,
                    namespace: namespace.clone(),
                    name: qualified.join("::"),
                });
            }
        }
        functions
    }

    pub(crate) fn project_signature(&self, function: &Function<'_, 'source>) -> Result<Signature> {
        self.project_signature_at(function.item, &function.namespace, &function.name)
    }

    fn project_signature_at(
        &self,
        item: Node<'_>,
        namespace: &[&str],
        name: &str,
    ) -> Result<Signature> {
        let scopes = self.scopes();
        let (_, list) = function_declarator(item)?;
        Ok(Signature {
            name: name.to_owned(),
            result: scopes.result_type(item, namespace)?,
            parameters: parameters(list, scopes.source)?
                .into_iter()
                .map(|param| {
                    scopes
                        .parameter_type(param, namespace)
                        .map(|ty| ty.parameter_spelling())
                })
                .collect::<Result<_>>()?,
        })
    }

    pub(crate) fn project_declarations(
        &self,
        function: &Function<'_, 'source>,
        signature: &Signature,
    ) -> Result<(bool, Vec<Origin>)> {
        let scopes = self.scopes();
        let name = identifier(function.name_node, scopes.source)?;
        let mut internal = self.has_static(function.item);
        let mut declarations = Vec::new();
        for item in scopes.find_call(&function.namespace, name, function.item.start_byte())? {
            let Some(decl) = matching_redeclaration(&scopes, item, &function.namespace, signature)?
            else {
                continue;
            };
            let origin = self
                .unit
                .origin(item.start_byte()..declaration_end(item, decl))
                .ok_or(Unresolved::UnmappedOrigin)?;
            internal |= self.has_static(item);
            declarations.push(origin);
        }
        Ok((internal, declarations))
    }

    pub(crate) fn has_static(&self, item: Node<'_>) -> bool {
        children(item).into_iter().any(|child| {
            child.kind() == "storage_class_specifier"
                && &self.unit.text()[child.byte_range()] == "static"
        })
    }

    pub(crate) fn project_reference(&self, expression: Node<'_>) -> Result<Origin> {
        let scopes = self.scopes();
        let operand = field(expression, "argument")?;
        let name = Name::parse(operand, scopes.source)?;
        if !name.absolute {
            let (statement, body) = enclosing_statement(expression)?;
            self.with_local_scope(body, |local| {
                local.visible(&name, &[], statement.start_byte())
            })?;
            if name.parts.len() > 1 {
                scopes.qualify(
                    Name::parse(operand, scopes.source)?,
                    &[],
                    expression.start_byte(),
                )?;
            }
        }
        let (last, namespace) = name
            .parts
            .split_last()
            .ok_or(Unresolved::UnsupportedSyntax)?;
        let mut declarations = scopes
            .find_call(namespace, last, expression.start_byte())?
            .into_iter();
        let first = declarations.next().ok_or(Unresolved::NoCandidate)?;
        let name = name.parts.join("::");
        let signature = self.project_signature_at(first, namespace, &name)?;
        for item in declarations {
            if self.project_signature_at(item, namespace, &name)? != signature {
                return Err(Unresolved::UnsupportedCandidate);
            }
        }
        let (declarator, _) = function_declarator(first)?;
        self.unit
            .origin(first.start_byte()..declaration_end(first, declarator))
            .ok_or(Unresolved::UnmappedOrigin)
    }

    pub(crate) fn project_record(&self, ty: Node<'_>, namespace: &[&str]) -> Result<Origin> {
        let (_, record) = self.scopes().record_site(ty, namespace, false)?;
        // The record name identifies the declaration without including its body.
        self.unit
            .origin(field(record, "name")?.byte_range())
            .ok_or(Unresolved::UnmappedOrigin)
    }
}

impl Lookup<'_> {
    pub(crate) fn clone_callee(&self, call: Node<'_>) -> Result<String> {
        let selected = if self.absolute_nullary_name(call).is_some() {
            self.resolve_absolute_nullary(call)?
        } else {
            self.resolve_discarded_call(call)?
        };
        let scopes = self.scopes();
        let name = Name::parse(field(call, "function")?, scopes.source)?;
        let (last, namespace) = name
            .parts
            .split_last()
            .ok_or(Unresolved::UnsupportedSyntax)?;
        let signature = &selected.declaration.signature;
        let mut internal = false;
        for item in scopes.find_call(namespace, last, call.start_byte())? {
            if matching_redeclaration(&scopes, item, namespace, signature)?.is_some() {
                internal |= self.has_static(item);
            }
        }
        let origin = selected
            .declaration
            .origin
            .spelling
            .ok_or(Unresolved::UnmappedOrigin)?;
        let entry = internal.then(|| crate::source::display_path(&self.unit.entry));
        Ok(format!(
            "{signature:?}:{entry:?}:{}:{}",
            crate::source::display_path(&origin.path),
            origin.bytes.start
        ))
    }
}

fn matching_redeclaration<'tree>(
    scopes: &Scopes<'tree, '_>,
    item: Node<'tree>,
    namespace: &[&str],
    signature: &Signature,
) -> Result<Option<Node<'tree>>> {
    let declarator = one_declarator(item)?;
    let params = parameters(field(declarator, "parameters")?, scopes.source)?;
    // Default arguments can make different arities callable with the same
    // argument count, but only equal parameter lists can redeclare a function.
    if params.len() != signature.parameters.len() {
        return Ok(None);
    }
    for (param, expected) in params.into_iter().zip(&signature.parameters) {
        if scopes
            .parameter_type(param, namespace)?
            .parameter_spelling()
            != *expected
        {
            return Ok(None);
        }
    }
    let (declarator, _) = function_declarator(item)?;
    Ok((scopes.result_type(item, namespace)? == signature.result).then_some(declarator))
}
