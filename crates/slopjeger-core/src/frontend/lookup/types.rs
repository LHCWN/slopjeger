use super::scope::{children, declarator_name, field, identifier, Name, Scopes};
use super::{Result, Unresolved};
use crate::frontend::parse_cpp;
use tree_sitter::Node;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Form {
    Value,
    Pointer,
    Reference,
}

#[derive(Debug, PartialEq, Eq)]
pub(super) struct Type {
    base: String,
    form: Form,
    constant: bool,
    empty_record: bool,
}

impl Type {
    pub fn spelling(&self) -> String {
        self.render(self.constant)
    }

    fn render(&self, constant: bool) -> String {
        let mut spelling = self.base.clone();
        if constant {
            spelling.push_str(" const");
        }
        spelling.push_str(match self.form {
            Form::Value => "",
            Form::Pointer => "*",
            Form::Reference => "&",
        });
        spelling
    }

    pub fn disjoint(&self, param: &Self) -> bool {
        self.base != param.base && (self.empty_record || param.empty_record)
    }

    pub fn exact_for(&self, param: &Self) -> bool {
        self.base == param.base
            && self.form == param.form
            && (self.form == Form::Value || self.constant == param.constant)
    }

    pub fn parameter_spelling(&self) -> String {
        self.render(self.form != Form::Value && self.constant)
    }
}

struct ObjectType<'tree> {
    specifier: Node<'tree>,
    form: Form,
    constant: bool,
}

fn object_type<'tree>(
    node: Node<'tree>,
    declarator: Option<Node<'tree>>,
    source: &str,
    parameter: bool,
) -> Result<ObjectType<'tree>> {
    let specifier = field(node, "type")?;
    let mut constant = false;
    let body = node.child_by_field_name("body");
    let default = node.child_by_field_name("default_value");
    for child in children(node) {
        if child == specifier
            || Some(child) == declarator
            || Some(child) == body
            || Some(child) == default
        {
            continue;
        }
        match child.kind() {
            "type_qualifier" if !constant && &source[child.byte_range()] == "const" => {
                constant = true
            }
            "attribute_declaration"
                if !parameter && super::type_neutral_attributes(child, source) => {}
            "storage_class_specifier"
                if matches!(&source[child.byte_range()], "extern" | "static" | "inline") => {}
            _ => return Err(Unresolved::UnsupportedSyntax),
        }
    }
    let form = match declarator.map(|node| node.kind()) {
        None | Some("identifier") => Form::Value,
        Some("function_declarator")
            if !parameter && matches!(node.kind(), "declaration" | "function_definition") =>
        {
            Form::Value
        }
        Some("pointer_declarator" | "abstract_pointer_declarator") => Form::Pointer,
        Some("reference_declarator" | "abstract_reference_declarator") => Form::Reference,
        _ => return Err(Unresolved::UnsupportedSyntax),
    };
    if let Some(decl) = declarator.filter(|_| form != Form::Value) {
        let mut parts = children(decl);
        if parameter && form == Form::Pointer {
            // Top-level pointer const disappears from a by-value parameter
            // type. The qualifier on the pointee was read from the specifier.
            if let Some(index) = parts.iter().position(|part| {
                part.kind() == "type_qualifier" && &source[part.byte_range()] == "const"
            }) {
                parts.remove(index);
            }
        }
        if (form == Form::Reference && !source[decl.byte_range()].starts_with('&'))
            || decl
                .children(&mut decl.walk())
                .any(|child| child.kind() == "&&")
            || parts.len() > 1
            || parts
                .first()
                .is_some_and(|child| child.kind() != "identifier")
        {
            return Err(Unresolved::UnsupportedSyntax);
        }
    }
    Ok(ObjectType {
        specifier,
        form,
        constant,
    })
}

fn primitive(node: Node<'_>, source: &str) -> Option<&'static str> {
    if node.kind() != "primitive_type" {
        return None;
    }
    match &source[node.byte_range()] {
        "void" => Some("void"),
        "int" => Some("int"),
        "char" => Some("char"),
        "bool" => Some("bool"),
        _ => None,
    }
}

impl<'tree, 's> Scopes<'tree, 's> {
    pub fn parameter_type(&self, param: Node<'tree>, scope: &[&'s str]) -> Result<Type> {
        let ty = object_type(
            param,
            param.child_by_field_name("declarator"),
            self.source,
            true,
        )?;
        let (base, empty_record) = if let Some(base) = primitive(ty.specifier, self.source) {
            if base == "void" {
                return Err(Unresolved::UnsupportedSyntax);
            }
            (base.to_owned(), false)
        } else {
            if ty.form == Form::Pointer {
                return Err(Unresolved::UnsupportedSyntax);
            }
            (self.record(ty.specifier, scope, true)?, true)
        };
        Ok(Type {
            base,
            form: ty.form,
            constant: ty.constant,
            empty_record,
        })
    }

    pub(super) fn record(
        &self,
        node: Node<'tree>,
        scope: &[&'s str],
        empty_only: bool,
    ) -> Result<String> {
        self.record_site(node, scope, empty_only)
            .map(|(name, _)| name)
    }

    pub(super) fn record_site(
        &self,
        node: Node<'tree>,
        scope: &[&'s str],
        empty_only: bool,
    ) -> Result<(String, Node<'tree>)> {
        let name = Name::parse(node, self.source)?;
        let path = self.qualify(name, scope, node.start_byte())?;
        let (last, namespace) = path.split_last().ok_or(Unresolved::UnsupportedCandidate)?;
        let declarations = self.find(namespace, last, node.start_byte())?;
        let [record] = declarations.as_slice() else {
            return Err(Unresolved::UnsupportedCandidate);
        };
        if !matches!(record.kind(), "struct_specifier" | "class_specifier") || record.has_error() {
            return Err(Unresolved::UnsupportedCandidate);
        }
        if empty_only {
            let body = field(*record, "body")?;
            if children(*record) != [field(*record, "name")?, body] || !children(body).is_empty() {
                return Err(Unresolved::UnsupportedCandidate);
            }
        }
        Ok((path.join("::"), *record))
    }

    pub fn result_type(&self, item: Node<'tree>, scope: &[&'s str]) -> Result<String> {
        let ty = object_type(item, Some(field(item, "declarator")?), self.source, false)?;
        let base = self.result_base(ty.specifier, scope, 0)?;
        Ok(Type {
            base,
            form: ty.form,
            constant: ty.constant,
            empty_record: false,
        }
        .spelling())
    }

    fn result_base(&self, node: Node<'tree>, scope: &[&'s str], depth: usize) -> Result<String> {
        if let Some(base) = primitive(node, self.source) {
            return Ok(base.to_owned());
        }
        let (mut path, last) = Name::split(node, self.source)?;
        if last.kind() != "template_type" {
            return self.record(node, scope, false);
        }
        if depth >= 8 || path.parts.is_empty() {
            return Err(Unresolved::UnsupportedCandidate);
        }
        path.parts
            .push(identifier(field(last, "name")?, self.source)?);
        let before = node.start_byte();
        let mut modeled = matches!(path.parts.as_slice(), ["std", name @ ("expected" | "optional")]
            if self.unit.modeled_header_before(name, before));
        if modeled && !path.absolute {
            for depth in 1..=scope.len() {
                modeled &= self.find(&scope[..depth], "std", before)?.is_empty();
            }
        }
        let qualified = if modeled {
            path.parts
        } else {
            self.qualify(path, scope, before)?
        };
        let name = match qualified.as_slice() {
            ["std", name @ ("expected" | "optional")] => *name,
            _ => return Err(Unresolved::UnsupportedCandidate),
        };
        let templates = self.find(&["std"], name, before)?;
        match templates.as_slice() {
            [] if modeled => (),
            [template] if template.kind() == "template_declaration" && !template.has_error() => {
                let record = children(*template)
                    .last()
                    .copied()
                    .ok_or(Unresolved::UnsupportedCandidate)?;
                if !matches!(record.kind(), "class_specifier" | "struct_specifier") {
                    return Err(Unresolved::UnsupportedCandidate);
                }
            }
            _ => return Err(Unresolved::UnsupportedCandidate),
        }
        let types = children(field(last, "arguments")?);
        if types.len() != if name == "expected" { 2 } else { 1 } {
            return Err(Unresolved::UnsupportedCandidate);
        }
        let arguments = types
            .into_iter()
            .map(|arg| {
                if arg.kind() != "type_descriptor" || children(arg).len() != 1 {
                    return Err(Unresolved::UnsupportedCandidate);
                }
                self.result_base(field(arg, "type")?, scope, depth + 1)
            })
            .collect::<Result<Vec<_>>>()?;
        Ok(format!("std::{name}<{}>", arguments.join(", ")))
    }
}

// Parse configured types with the same declarator subset used by lookup.
// Model identities name record and namespace types from global scope.
pub(super) fn canonical_type(spelling: &str, parameter: bool) -> Option<String> {
    const PREFIX: &str = "void model(";
    let spelling = spelling.trim();
    let end = PREFIX.len() + spelling.len();
    let source = format!("{PREFIX}{spelling});");
    let tree = parse_cpp(source.as_bytes())?;
    let root = tree.root_node();
    if root.has_error() {
        return None;
    }
    let [declaration] = children(root).try_into().ok()?;
    let function = field(declaration, "declarator").ok()?;
    let list = field(function, "parameters").ok()?;
    let [param] = children(list).try_into().ok()?;
    if param.kind() != "parameter_declaration"
        || declaration.byte_range() != (0..source.len())
        || list.byte_range() != (PREFIX.len() - 1..end + 1)
        || param.byte_range() != (PREFIX.len()..end)
        || param
            .named_children(&mut param.walk())
            .any(|part| part.kind() == "storage_class_specifier")
    {
        return None;
    }
    let declarator = param.child_by_field_name("declarator");
    if let Some(decl) = declarator {
        if declarator_name(decl, &source).ok()?.is_some() {
            return None;
        }
    }
    let ty = object_type(param, declarator, &source, parameter).ok()?;
    let base = config_base(ty.specifier, &source, 0)?;
    if parameter && base == "void" && ty.form == Form::Value && ty.constant {
        return None;
    }
    let ty = Type {
        base,
        form: ty.form,
        constant: ty.constant,
        empty_record: false,
    };
    Some(if parameter {
        ty.parameter_spelling()
    } else {
        ty.spelling()
    })
}

fn config_base(node: Node<'_>, source: &str, depth: usize) -> Option<String> {
    if let Some(base) = primitive(node, source) {
        return Some(base.to_owned());
    }
    let (mut name, last) = Name::split(node, source).ok()?;
    if last.kind() == "template_type" && depth < 8 {
        name.parts
            .push(identifier(field(last, "name").ok()?, source).ok()?);
        let arity = match name.parts.as_slice() {
            ["std", "expected"] => 2,
            ["std", "optional"] => 1,
            _ => return None,
        };
        let args = children(field(last, "arguments").ok()?);
        if args.len() != arity {
            return None;
        }
        let spelling = args
            .into_iter()
            .map(|arg| {
                if arg.kind() != "type_descriptor" || children(arg).len() != 1 {
                    return None;
                }
                config_base(field(arg, "type").ok()?, source, depth + 1)
            })
            .collect::<Option<Vec<_>>>()?;
        return Some(format!(
            "{}<{}>",
            name.parts.join("::"),
            spelling.join(", ")
        ));
    }
    name.parts.push(identifier(last, source).ok()?);
    Some(name.parts.join("::"))
}
