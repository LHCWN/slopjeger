//! Direct-call lookup on a single complete preprocessing context.
mod negation;
pub(crate) mod project;
mod scope;
mod types;

use super::preprocess::{CoverageReason, Origin, TranslationUnit};
use negation::Negations;
pub(crate) use scope::plain_identifier;
use scope::{children, declarator_name, field, identifier, Name, ScopeIndex, Scopes, Site};
use std::collections::BTreeMap;
use std::ops::Range;
use std::sync::{Mutex, OnceLock};
use tree_sitter::{Node, Tree};
use types::Type;

#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, serde::Serialize)]
pub struct Signature {
    /// Canonical namespace-qualified name, with no leading `::`.
    pub name: String,
    pub parameters: Vec<String>,
    pub result: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Declaration {
    pub signature: Signature,
    pub origin: Origin,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SelectedCall {
    pub origin: Origin,
    pub declaration: Declaration,
    pub nodiscard: Option<Origin>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Unresolved {
    Preprocessing(CoverageReason),
    ParserUnavailable,
    UnsupportedSyntax,
    UnknownArgument,
    NoCandidate,
    /// A visible declaration or name lookup feature can affect selection.
    UnsupportedCandidate,
    /// These declarations may compete. Conversion ranking is unavailable.
    Candidates(Vec<Declaration>),
    UnmappedOrigin,
}

type Result<T> = std::result::Result<T, Unresolved>;

pub struct Lookup<'a> {
    unit: &'a TranslationUnit,
    tree: Tree,
    index: OnceLock<ScopeIndex<'a>>,
    locals: Mutex<BTreeMap<usize, LocalScope<'a>>>,
    negations: OnceLock<Negations<'a>>,
}

struct Overload<'tree> {
    declarations: Vec<(Node<'tree>, Node<'tree>)>,
    defaulted: Vec<bool>,
    exact: bool,
}

struct WrittenDeclaration<'tree> {
    item: Node<'tree>,
    function: Node<'tree>,
    parameters: Vec<Node<'tree>>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum CallScope {
    Qualified,
    AllowUnqualifiedNullary,
    AbsoluteNullary,
}

impl<'a> Lookup<'a> {
    pub fn new(unit: &'a TranslationUnit) -> Result<Self> {
        if let Some(gap) = unit.coverage_gap() {
            return Err(Unresolved::Preprocessing(gap.reason));
        }
        Self::for_scan(unit)
    }

    pub(crate) fn for_scan(unit: &'a TranslationUnit) -> Result<Self> {
        let tree = unit
            .parse_recovered()
            .ok_or(Unresolved::ParserUnavailable)?;
        Ok(Self {
            unit,
            tree,
            index: OnceLock::new(),
            locals: Mutex::new(BTreeMap::new()),
            negations: OnceLock::new(),
        })
    }

    pub fn tree(&self) -> &Tree {
        &self.tree
    }

    pub(crate) fn may_overload_negation(
        &self,
        body: Node<'_>,
        guard: Node<'_>,
        call: &SelectedCall,
    ) -> bool {
        let negations = self
            .negations
            .get_or_init(|| Negations::new(self.tree.root_node(), self.unit.text()));
        negations.may_apply(
            &self.scopes(),
            body,
            guard.start_byte(),
            &call.declaration.signature.result,
        )
    }

    pub(crate) fn function_result(&self, function: Node<'_>) -> Result<String> {
        self.scopes().result_type(function, &[])
    }

    pub(crate) fn function_name(&self, function: Node<'_>) -> Result<&'a str> {
        let (declarator, _) = function_declarator(function)?;
        identifier(field(declarator, "declarator")?, self.unit.text())
    }

    pub(crate) fn modeled_container<'tree>(
        &self,
        ty: Node<'tree>,
        body: Node<'_>,
    ) -> Option<(crate::models::containers::Container<'a>, Node<'tree>)> {
        let (path, template) = Name::split(ty, self.unit.text()).ok()?;
        if path.parts != ["std"] || template.kind() != "template_type" {
            return None;
        }
        let name = identifier(field(template, "name").ok()?, self.unit.text()).ok()?;
        let model = crate::models::containers::Container::from_name(name)?;
        let offset = ty.start_byte();
        if !self.unit.modeled_header_before(model.header(), offset)
            || !self.scopes().find(&["std"], name, offset).ok()?.is_empty()
        {
            return None;
        }
        if !path.absolute {
            self.with_local_scope(body, |local| local.visible(&path, &[], offset))
                .ok()?;
        }
        Some((model, field(template, "arguments").ok()?))
    }

    /// The outer statement and the use are connected by branches with no
    /// intervening local declarations.
    pub(crate) fn resolve_local_record(
        &self,
        body: Node<'_>,
        statement: Node<'_>,
        ty: Node<'_>,
        empty_only: bool,
    ) -> Result<String> {
        let scopes = self.scopes();
        let name = Name::parse(ty, scopes.source)?;
        self.with_local_scope(body, |local| {
            local.visible(&name, &[], statement.start_byte())
        })?;
        scopes.record(ty, &[], empty_only)
    }

    pub(crate) fn resolves_standard_unexpected(
        &self,
        body: Node<'_>,
        statement: Node<'_>,
        name: Node<'_>,
    ) -> Result<bool> {
        let scopes = self.scopes();
        let mut last = name;
        while last.kind() == "qualified_identifier" {
            last = field(last, "name")?;
        }
        let template_id = matches!(last.kind(), "template_type" | "template_function");
        let identifier_node = if template_id {
            field(last, "name")?
        } else {
            last
        };
        if identifier(identifier_node, scopes.source) != Ok("unexpected") {
            return Ok(false);
        }
        let (mut parsed, _) = Name::split(name, scopes.source)?;
        if parsed.parts != ["std"] {
            return Ok(false);
        }
        if template_id {
            let arguments = children(field(last, "arguments")?);
            if !matches!(arguments.as_slice(), [argument] if argument.kind() == "type_descriptor") {
                return Err(Unresolved::UnsupportedCandidate);
            }
        }
        parsed.parts.push("unexpected");
        self.with_local_scope(body, |local| {
            local.visible(&parsed, &[], statement.start_byte())
        })?;
        let candidates = scopes.find(&["std"], "unexpected", name.start_byte())?;
        let mut definitions = 0;
        for item in candidates {
            let declaration = if item.kind() == "template_declaration" {
                *children(item)
                    .last()
                    .ok_or(Unresolved::UnsupportedCandidate)?
            } else {
                item
            };
            if declaration.has_error() {
                return Err(Unresolved::UnsupportedCandidate);
            }
            if matches!(declaration.kind(), "class_specifier" | "struct_specifier") {
                let [parameter]: [Node<'_>; 1] = children(field(item, "parameters")?)
                    .try_into()
                    .map_err(|_| Unresolved::UnsupportedCandidate)?;
                if item.kind() != "template_declaration"
                    || parameter.kind() != "type_parameter_declaration"
                    || identifier(field(declaration, "name")?, scopes.source)? != "unexpected"
                {
                    return Err(Unresolved::UnsupportedCandidate);
                }
                definitions += usize::from(declaration.child_by_field_name("body").is_some());
            } else if !unexpected_deduction_guide(declaration, scopes.source)? {
                return Err(Unresolved::UnsupportedCandidate);
            }
        }
        if definitions != 1 {
            return Err(Unresolved::UnsupportedCandidate);
        }
        Ok(true)
    }

    pub(crate) fn function_signature(
        &self,
        function: Node<'_>,
        result: String,
    ) -> Result<Signature> {
        let scopes = self.scopes();
        let (declarator, list) = function_declarator(function)?;
        Ok(Signature {
            name: identifier(field(declarator, "declarator")?, scopes.source)?.to_owned(),
            parameters: parameters(list, scopes.source)?
                .into_iter()
                .map(|param| {
                    scopes
                        .parameter_type(param, &[])
                        .map(|ty| ty.parameter_spelling())
                })
                .collect::<Result<_>>()?,
            result,
        })
    }

    /// The local rule calls this for a return adjacent to the call's binding,
    /// with no declarations in the guard or the return's block.
    pub(crate) fn resolve_nullopt(&self, expression: Node<'_>, call: Node<'_>) -> Result<()> {
        let scopes = self.scopes();
        let name = Name::parse(expression, scopes.source)?;
        if name.parts != ["std", "nullopt"] {
            return Err(Unresolved::UnsupportedSyntax);
        }
        if !name.absolute {
            self.argument_types(call, &name, &[], &scopes)?;
        }
        let declarations = scopes.find(&["std"], "nullopt", expression.start_byte())?;
        if declarations.is_empty()
            && self
                .unit
                .modeled_header_before("optional", expression.start_byte())
        {
            return Ok(());
        }
        let [declaration] = declarations.as_slice() else {
            return Err(Unresolved::NoCandidate);
        };
        if declaration.kind() != "declaration" || declaration.has_error() {
            return Err(Unresolved::UnsupportedCandidate);
        }
        let mut declarator = scope::one_declarator(*declaration)?;
        if declarator.kind() == "init_declarator" {
            declarator = field(declarator, "declarator")?;
        }
        if identifier(declarator, scopes.source)? != "nullopt"
            || scopes.record(field(*declaration, "type")?, &["std"], false)? != "std::nullopt_t"
        {
            return Err(Unresolved::UnsupportedCandidate);
        }
        Ok(())
    }

    fn scopes(&self) -> Scopes<'_, '_> {
        let root = self.tree.root_node();
        let source = self.unit.text();
        let index = self.index.get_or_init(|| ScopeIndex::new(root, source));
        Scopes::new(root, source, index, self.unit)
    }

    /// Resolve the exact range of a call expression in the preprocessed text.
    /// The returned evidence uses original snapshot byte ranges.
    pub fn resolve_call(&self, bytes: Range<usize>) -> Result<SelectedCall> {
        if bytes.is_empty() || self.unit.text().get(bytes.clone()).is_none() {
            return Err(Unresolved::UnsupportedSyntax);
        }
        let root = self.tree.root_node();
        let call = root
            .descendant_for_byte_range(bytes.start, bytes.end)
            .filter(|node| node.kind() == "call_expression" && node.byte_range() == bytes)
            .ok_or(Unresolved::UnsupportedSyntax)?;
        self.resolve_call_node(call)
    }

    pub(crate) fn resolve_call_node(&self, call: Node<'_>) -> Result<SelectedCall> {
        self.resolve(call, CallScope::Qualified)
    }

    pub(crate) fn resolve_discarded_call(&self, call: Node<'_>) -> Result<SelectedCall> {
        self.resolve(call, CallScope::AllowUnqualifiedNullary)
    }

    pub(crate) fn resolve_absolute_nullary(&self, call: Node<'_>) -> Result<SelectedCall> {
        self.resolve(call, CallScope::AbsoluteNullary)
    }

    pub(crate) fn absolute_nullary_name(&self, call: Node<'_>) -> Option<String> {
        if call.kind() != "call_expression" || !children(field(call, "arguments").ok()?).is_empty()
        {
            return None;
        }
        let callee = Name::parse(field(call, "function").ok()?, self.unit.text()).ok()?;
        callee.absolute.then(|| callee.parts.join("::"))
    }

    fn resolve(&self, call: Node<'_>, scope: CallScope) -> Result<SelectedCall> {
        if call.kind() != "call_expression" || call.has_error() {
            return Err(Unresolved::UnsupportedSyntax);
        }

        let source = self.unit.text();
        let callee = Name::parse(field(call, "function")?, source)?;
        let args = children(field(call, "arguments")?);
        let qualified = callee.parts.len() >= 2 || callee.absolute;
        // A nullary call cannot have argument-dependent candidates. Ordinary
        // lookup still has to rule out local shadows and using declarations.
        if !(qualified || scope == CallScope::AllowUnqualifiedNullary && args.is_empty()) {
            return Err(Unresolved::UnsupportedSyntax);
        }
        let scopes = self.scopes();
        let arguments = if scope == CallScope::AbsoluteNullary {
            if !callee.absolute || !args.is_empty() {
                return Err(Unresolved::UnsupportedSyntax);
            }
            Vec::new()
        } else {
            self.argument_types(call, &callee, &args, &scopes)?
        };

        let (name, namespace) = callee
            .parts
            .split_last()
            .ok_or(Unresolved::UnsupportedSyntax)?;
        let before = call.start_byte();
        let mut possible_defaults = BTreeMap::new();
        let mut declarations = Vec::new();
        for item in scopes.find_call(namespace, name, before)? {
            let (function, list) =
                function_declarator(item).map_err(|_| Unresolved::UnsupportedCandidate)?;
            if identifier(field(function, "declarator")?, source)? != *name {
                return Err(Unresolved::UnsupportedCandidate);
            }
            let parameters =
                parameters(list, source).map_err(|_| Unresolved::UnsupportedCandidate)?;
            if arguments.len() > parameters.len() {
                continue;
            }
            let defaults = possible_defaults
                .entry(parameters.len())
                .or_insert_with(|| vec![false; parameters.len()]);
            accumulate_defaults(defaults, &parameters);
            declarations.push(WrittenDeclaration {
                item,
                function,
                parameters,
            });
        }

        let mut overloads = BTreeMap::new();
        for WrittenDeclaration {
            item,
            function,
            parameters,
        } in declarations
        {
            // Even defaults from different overloads cannot make this arity
            // viable if a required position has no visible default at all.
            if !accepts_arity(&possible_defaults[&parameters.len()], arguments.len()) {
                continue;
            }

            let parameter_types = parameters
                .iter()
                .map(|param| scopes.parameter_type(*param, namespace))
                .collect::<Result<Vec<_>>>()
                .map_err(|_| Unresolved::UnsupportedCandidate)?;
            let paired = arguments.iter().zip(&parameter_types);
            if paired.clone().any(|(arg, param)| arg.disjoint(param)) {
                continue;
            }

            let exact = paired.into_iter().all(|(arg, param)| arg.exact_for(param));
            let key: Vec<_> = parameter_types
                .iter()
                .map(Type::parameter_spelling)
                .collect();
            let overload = overloads.entry(key).or_insert_with(|| Overload {
                declarations: Vec::new(),
                defaulted: vec![false; parameters.len()],
                exact,
            });
            accumulate_defaults(&mut overload.defaulted, &parameters);
            overload.declarations.push((item, function));
        }

        let mut overloads: Vec<_> = overloads.into_iter().collect();
        overloads.sort_by_key(|(_, overload)| overload.declarations[0].0.start_byte());
        let mut candidates = Vec::new();
        for (parameters, overload) in overloads {
            if !accepts_arity(&overload.defaulted, arguments.len()) {
                continue;
            }
            let (item, function) = overload.declarations[0];
            let result = scopes.result_type(item, namespace)?;
            for &(declaration, _) in &overload.declarations[1..] {
                if scopes.result_type(declaration, namespace)? != result {
                    return Err(Unresolved::UnsupportedCandidate);
                }
            }
            let origin = self
                .unit
                .origin(item.start_byte()..declaration_end(item, function))
                .ok_or(Unresolved::UnmappedOrigin)?;
            candidates.push((
                overload.exact,
                Declaration {
                    signature: Signature {
                        name: callee.parts.join("::"),
                        parameters,
                        result,
                    },
                    origin,
                },
                overload.declarations.iter().find_map(|(item, _)| {
                    let attribute = children(*item)
                        .into_iter()
                        .find_map(|node| nodiscard(node, source))?;
                    self.unit.origin(attribute.byte_range())
                }),
            ));
        }

        if candidates.is_empty() {
            return Err(Unresolved::NoCandidate);
        }
        if !matches!(candidates.as_slice(), [(true, _, _)]) {
            return Err(Unresolved::Candidates(
                candidates.into_iter().map(|(_, decl, _)| decl).collect(),
            ));
        }
        let (_, declaration, nodiscard) = candidates.remove(0);
        let origin = self
            .unit
            .origin(call.byte_range())
            .ok_or(Unresolved::UnmappedOrigin)?;
        Ok(SelectedCall {
            origin,
            declaration,
            nodiscard,
        })
    }

    fn argument_types(
        &self,
        call: Node<'_>,
        callee: &Name<'_>,
        args: &[Node<'_>],
        scopes: &Scopes<'_, '_>,
    ) -> Result<Vec<Type>> {
        let (statement, body) = enclosing_statement(call)?;
        let args = args
            .iter()
            .map(|arg| identifier(*arg, scopes.source).map_err(|_| Unresolved::UnknownArgument))
            .collect::<Result<Vec<_>>>()?;
        self.with_local_scope(body, |local| {
            local.visible(callee, &args, statement.start_byte())?;
            args.into_iter()
                .map(|arg| {
                    let site = local
                        .parameters
                        .get(arg)
                        .ok_or(Unresolved::UnknownArgument)?;
                    let parameter = site.node(self.tree.root_node())?;
                    scopes
                        .parameter_type(parameter, &[])
                        .map_err(|_| Unresolved::UnknownArgument)
                })
                .collect()
        })
    }

    fn with_local_scope<T>(
        &self,
        body: Node<'_>,
        check: impl FnOnce(&LocalScope<'a>) -> Result<T>,
    ) -> Result<T> {
        use std::collections::btree_map::Entry;
        let mut locals = self.locals.lock().expect("local scope cache");
        let local = match locals.entry(body.start_byte()) {
            Entry::Occupied(entry) => entry.into_mut(),
            Entry::Vacant(entry) => entry.insert(LocalScope::new(body, self.unit.text())?),
        };
        check(local)
    }
}

fn unexpected_deduction_guide(declaration: Node<'_>, source: &str) -> Result<bool> {
    // A deduction guide has no leading return type. A conflicting
    // function with a trailing return type is still a different binding.
    if declaration.kind() != "declaration" || declaration.child_by_field_name("type").is_some() {
        return Ok(false);
    }
    let function = scope::one_declarator(declaration)?;
    if function.kind() != "function_declarator"
        || identifier(field(function, "declarator")?, source)? != "unexpected"
    {
        return Ok(false);
    }
    let trailing = children(function)
        .into_iter()
        .find(|child| child.kind() == "trailing_return_type")
        .ok_or(Unresolved::UnsupportedCandidate)?;
    let [target]: [Node<'_>; 1] = children(trailing)
        .try_into()
        .map_err(|_| Unresolved::UnsupportedCandidate)?;
    let (path, template) = Name::split(field(target, "type")?, source)?;
    let names_standard_template = path.parts == ["std"] || path.parts.is_empty() && !path.absolute;
    if !names_standard_template
        || template.kind() != "template_type"
        || identifier(field(template, "name")?, source)? != "unexpected"
    {
        return Ok(false);
    }
    let arguments = children(field(template, "arguments")?);
    Ok(matches!(arguments.as_slice(), [argument] if argument.kind() == "type_descriptor"))
}

fn nodiscard<'tree>(node: Node<'tree>, source: &str) -> Option<Node<'tree>> {
    if node.kind() != "attribute_declaration" {
        return None;
    }
    let attributes = children(node);
    (attributes.iter().all(|attr| attr.kind() == "attribute")
        && attributes
            .iter()
            .any(|&attr| standard_attribute_name(attr, source) == Some("nodiscard")))
    .then_some(node)
}

fn type_neutral_attributes(node: Node<'_>, source: &str) -> bool {
    nodiscard(node, source).is_some()
        || children(node).into_iter().all(|attr| {
            matches!(
                standard_attribute_name(attr, source),
                Some("maybe_unused" | "deprecated")
            )
        })
}

fn standard_attribute_name<'s>(attribute: Node<'_>, source: &'s str) -> Option<&'s str> {
    if attribute.kind() != "attribute" || attribute.child_by_field_name("prefix").is_some() {
        return None;
    }
    let name = field(attribute, "name").ok()?;
    Some(&source[name.byte_range()])
}

pub(crate) fn spells_standard_nullopt(expression: Node<'_>, source: &str) -> bool {
    Name::parse(expression, source).is_ok_and(|name| name.parts == ["std", "nullopt"])
}

fn declaration_end(item: Node<'_>, function: Node<'_>) -> usize {
    if item.kind() == "function_definition" {
        function.end_byte()
    } else {
        item.end_byte()
    }
}

fn function_declarator(item: Node<'_>) -> Result<(Node<'_>, Node<'_>)> {
    if !matches!(item.kind(), "declaration" | "function_definition") {
        return Err(Unresolved::UnsupportedSyntax);
    }
    let function = scope::one_declarator(item)?;
    if function.kind() != "function_declarator" || function.has_error() {
        return Err(Unresolved::UnsupportedSyntax);
    }
    let list = field(function, "parameters")?;
    if children(function) != [field(function, "declarator")?, list] {
        return Err(Unresolved::UnsupportedSyntax);
    }
    Ok((function, list))
}

fn parameters<'tree>(list: Node<'tree>, source: &str) -> Result<Vec<Node<'tree>>> {
    let params = children(list);
    // The variadic marker can be anonymous in the CST.
    if list
        .children(&mut list.walk())
        .any(|token| token.kind() == "...")
        || params.iter().any(|param| {
            !matches!(
                param.kind(),
                "parameter_declaration" | "optional_parameter_declaration"
            )
        })
    {
        return Err(Unresolved::UnsupportedSyntax);
    }
    if let [param] = params.as_slice() {
        let ty = field(*param, "type")?;
        if param.kind() == "parameter_declaration"
            && ty.kind() == "primitive_type"
            && &source[ty.byte_range()] == "void"
            && children(*param) == [ty]
        {
            return Ok(Vec::new());
        }
    }
    Ok(params)
}

fn accumulate_defaults(defaults: &mut [bool], parameters: &[Node<'_>]) {
    for (has_default, parameter) in defaults.iter_mut().zip(parameters) {
        *has_default |= parameter.kind() == "optional_parameter_declaration";
    }
}

// Adapted from Pathologist trace-ir/src/symbol.rs, Function::takes_argument_count.
// Copyright (c) 2024 trace contributors. See LICENSE-Pathologist and THIRD_PARTY.md.
fn accepts_arity(defaulted: &[bool], supplied: usize) -> bool {
    let required = defaulted
        .iter()
        .rposition(|has_default| !has_default)
        .map_or(0, |last| last + 1);
    (required..=defaulted.len()).contains(&supplied)
}

struct LocalScope<'s> {
    parameters: BTreeMap<&'s str, Site>,
    declarations: BTreeMap<&'s str, usize>,
    barrier: Option<(usize, Unresolved)>,
}

impl<'s> LocalScope<'s> {
    fn visible(&self, callee: &Name<'_>, args: &[&str], before: usize) -> Result<()> {
        if let Some((offset, reason)) = &self.barrier {
            if *offset <= before {
                return Err(reason.clone());
            }
        }
        let qualifier = (!callee.absolute).then(|| callee.parts[0]);
        if args.iter().copied().chain(qualifier).any(|name| {
            self.declarations
                .get(name)
                .is_some_and(|offset| *offset <= before)
        }) {
            return Err(Unresolved::UnknownArgument);
        }
        if qualifier.is_some_and(|name| self.parameters.contains_key(name)) {
            return Err(Unresolved::UnsupportedSyntax);
        }
        Ok(())
    }

    fn new(body: Node<'_>, source: &'s str) -> Result<Self> {
        let function = body.parent().ok_or(Unresolved::UnsupportedSyntax)?;
        if function.kind() != "function_definition"
            || function
                .parent()
                .is_none_or(|parent| parent.kind() != "translation_unit")
            || field(function, "body")? != body
        {
            return Err(Unresolved::UnsupportedSyntax);
        }
        let (declarator, params) = function_declarator(function)?;
        identifier(field(declarator, "declarator")?, source)?;
        let mut local = Self {
            parameters: BTreeMap::new(),
            declarations: BTreeMap::new(),
            barrier: None,
        };
        for parameter in parameters(params, source)? {
            if let Some(decl) = parameter.child_by_field_name("declarator") {
                if let Some(name) = declarator_name(decl, source)? {
                    local.parameters.entry(name).or_insert(Site::new(parameter));
                }
            }
        }
        for statement in children(body) {
            let names = match statement.kind() {
                "declaration" | "enum_specifier" if scope::declaration_names_intact(statement) => {
                    scope::declared_names(statement, source)
                }
                // These statements cannot introduce a binding into the containing block.
                "expression_statement"
                | "return_statement"
                | "compound_statement"
                | "if_statement"
                | "for_statement"
                | "for_range_loop"
                | "while_statement"
                | "do_statement"
                | "switch_statement"
                | "try_statement"
                | "throw_statement" => continue,
                _ => Err(Unresolved::UnsupportedSyntax),
            };
            match names {
                Ok(names) => {
                    for name in names {
                        local
                            .declarations
                            .entry(name)
                            .or_insert(statement.start_byte());
                    }
                }
                Err(reason) => {
                    local.barrier = Some((statement.start_byte(), reason));
                    break;
                }
            }
        }
        Ok(local)
    }
}

fn enclosing_statement(call: Node<'_>) -> Result<(Node<'_>, Node<'_>)> {
    let mut node = call;
    while let Some(parent) = node.parent() {
        match parent.kind() {
            "compound_statement"
                if matches!(
                    node.kind(),
                    "expression_statement" | "return_statement" | "declaration"
                ) && !node.has_error() =>
            {
                return Ok((node, parent));
            }
            "parenthesized_expression"
            | "expression_statement"
            | "return_statement"
            | "init_declarator"
            | "declaration" => node = parent,
            _ => break,
        }
    }
    Err(Unresolved::UnsupportedSyntax)
}

pub(crate) fn canonical_type(spelling: &str, parameter: bool) -> Option<String> {
    types::canonical_type(spelling, parameter)
}
