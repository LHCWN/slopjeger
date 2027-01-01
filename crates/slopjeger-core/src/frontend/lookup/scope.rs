use super::{Result, Unresolved};
use std::collections::BTreeMap;
use tree_sitter::Node;

pub(super) fn field<'tree>(node: Node<'tree>, name: &str) -> Result<Node<'tree>> {
    node.child_by_field_name(name)
        .ok_or(Unresolved::UnsupportedSyntax)
}

pub(super) fn children(node: Node<'_>) -> Vec<Node<'_>> {
    node.named_children(&mut node.walk())
        .filter(|child| child.kind() != "comment")
        .collect()
}

pub(crate) fn plain_identifier(text: &str) -> bool {
    let mut bytes = text.bytes();
    bytes
        .next()
        .is_some_and(|b| b.is_ascii_alphabetic() || b == b'_')
        && bytes.all(|b| b.is_ascii_alphanumeric() || b == b'_')
}

pub(super) fn identifier<'s>(node: Node<'_>, source: &'s str) -> Result<&'s str> {
    let text = &source[node.byte_range()];
    if matches!(
        node.kind(),
        "identifier" | "type_identifier" | "namespace_identifier"
    ) && plain_identifier(text)
    {
        Ok(text)
    } else {
        Err(Unresolved::UnsupportedSyntax)
    }
}

pub(super) struct Name<'s> {
    pub absolute: bool,
    pub parts: Vec<&'s str>,
}

impl<'s> Name<'s> {
    pub fn parse(node: Node<'_>, source: &'s str) -> Result<Self> {
        let (mut name, last) = Self::split(node, source)?;
        name.parts.push(identifier(last, source)?);
        Ok(name)
    }

    /// Split a qualified-id at the final component, which can be a template-id.
    pub fn split<'tree>(mut node: Node<'tree>, source: &'s str) -> Result<(Self, Node<'tree>)> {
        let mut name = Self {
            absolute: false,
            parts: Vec::new(),
        };
        while node.kind() == "qualified_identifier" {
            let scope = node.child_by_field_name("scope");
            match scope {
                Some(scope) => name.parts.push(identifier(scope, source)?),
                None if name.parts.is_empty() && !name.absolute => name.absolute = true,
                None => return Err(Unresolved::UnsupportedSyntax),
            }
            let next = field(node, "name")?;
            if children(node).len() != usize::from(scope.is_some()) + 1
                || node
                    .children(&mut node.walk())
                    .any(|child| child.kind() == "template")
            {
                return Err(Unresolved::UnsupportedSyntax);
            }
            node = next;
        }
        Ok((name, node))
    }
}

pub(super) fn one_declarator(node: Node<'_>) -> Result<Node<'_>> {
    let mut cursor = node.walk();
    let mut decls = node.children_by_field_name("declarator", &mut cursor);
    let decl = decls.next().ok_or(Unresolved::UnsupportedSyntax)?;
    if decls.next().is_some() {
        return Err(Unresolved::UnsupportedSyntax);
    }
    Ok(decl)
}

pub(super) fn declarator_name<'s>(node: Node<'_>, source: &'s str) -> Result<Option<&'s str>> {
    match declarator_id(node)? {
        Some(id) if matches!(id.kind(), "identifier" | "type_identifier") => {
            identifier(id, source).map(Some)
        }
        _ => Ok(None),
    }
}

pub(super) fn declarator_id(mut node: Node<'_>) -> Result<Option<Node<'_>>> {
    loop {
        match node.kind() {
            "identifier" | "type_identifier" | "qualified_identifier" => return Ok(Some(node)),
            "reference_declarator" | "parenthesized_declarator" => {
                node = *children(node)
                    .first()
                    .ok_or(Unresolved::UnsupportedSyntax)?;
            }
            "abstract_pointer_declarator" | "abstract_reference_declarator" => return Ok(None),
            "function_declarator"
            | "pointer_declarator"
            | "init_declarator"
            | "array_declarator" => {
                node = field(node, "declarator")?;
            }
            "operator_name" => return Ok(None),
            _ => return Err(Unresolved::UnsupportedSyntax),
        }
    }
}

pub(super) fn declared_names<'s>(node: Node<'_>, source: &'s str) -> Result<Vec<&'s str>> {
    if node.kind() == "enum_specifier" {
        return Ok(vec![scoped_enum_name(node, source)?]);
    }
    let mut cursor = node.walk();
    let mut names = Vec::new();
    for child in node.children_by_field_name("declarator", &mut cursor) {
        names.extend(declarator_name(child, source)?);
    }
    if let Some(ty) = node.child_by_field_name("type") {
        if matches!(
            ty.kind(),
            "struct_specifier" | "class_specifier" | "union_specifier" | "enum_specifier"
        ) {
            if ty.kind() == "enum_specifier" {
                names.push(scoped_enum_name(ty, source)?);
            } else if let Some(name) = ty.child_by_field_name("name") {
                names.push(identifier(name, source)?);
            }
        }
    }
    Ok(names)
}

fn scoped_enum_name<'s>(node: Node<'_>, source: &'s str) -> Result<&'s str> {
    // Unscoped enumerators can introduce additional names in the surrounding scope.
    if !node
        .children(&mut node.walk())
        .any(|token| matches!(token.kind(), "class" | "struct"))
    {
        return Err(Unresolved::UnsupportedSyntax);
    }
    identifier(field(node, "name")?, source)
}

pub(super) fn declaration_names_intact(node: Node<'_>) -> bool {
    !node.has_error()
        || node.children(&mut node.walk()).all(|child| {
            !child.has_error()
                || child.kind() == "init_declarator"
                    && child.child_by_field_name("value").is_some_and(|value| {
                        !value.is_missing()
                            && initializer_recovery_is_local(value)
                            && child
                                .children(&mut child.walk())
                                .all(|part| part == value || !part.has_error())
                    })
        })
}

fn initializer_recovery_is_local(value: Node<'_>) -> bool {
    let mut pending = vec![value];
    while let Some(node) = pending.pop() {
        // A placeholder for an expression leaves the declaration boundaries
        // intact. Skipped tokens or missing delimiters can hide a binding.
        if node.is_error() || (node.is_missing() && node.kind() != "identifier") {
            return false;
        }
        pending.extend(node.children(&mut node.walk()).filter(Node::has_error));
    }
    true
}

fn introduced_names<'s>(item: Node<'_>, source: &'s str) -> Result<Vec<&'s str>> {
    if item.has_error() {
        let intact = match item.kind() {
            "declaration" => declaration_names_intact(item),
            "namespace_definition" | "function_definition" => {
                let body = field(item, "body")?;
                item.children(&mut item.walk())
                    .all(|node| node == body || !node.has_error())
            }
            _ => false,
        };
        if !intact {
            return Err(Unresolved::UnsupportedCandidate);
        }
    }
    match item.kind() {
        "namespace_definition" => {
            // Inline and anonymous namespaces add implicit using-directives.
            if item
                .children(&mut item.walk())
                .any(|child| child.kind() == "inline")
            {
                return Err(Unresolved::UnsupportedCandidate);
            }
            Ok(vec![identifier(field(item, "name")?, source)?])
        }
        "struct_specifier"
        | "class_specifier"
        | "union_specifier"
        | "namespace_alias_definition"
        | "alias_declaration"
        | "concept_definition" => Ok(vec![identifier(field(item, "name")?, source)?]),
        "declaration" | "function_definition" | "type_definition" | "enum_specifier" => {
            declared_names(item, source)
        }
        "template_declaration" => {
            let declaration = children(item)
                .last()
                .copied()
                .ok_or(Unresolved::UnsupportedSyntax)?;
            if declaration.kind() == "template_declaration" {
                return Err(Unresolved::UnsupportedCandidate);
            }
            introduced_names(declaration, source)
        }
        "static_assert_declaration" | "empty_declaration" => Ok(Vec::new()),
        // These include using declarations, linkage blocks and parser recovery
        // nodes that could hide declarations in the queried scope.
        _ => Err(Unresolved::UnsupportedCandidate),
    }
}

/// A reference into the tree that can be stored alongside its owner.
#[derive(Clone, Copy)]
pub(super) struct Site {
    start: usize,
    end: usize,
    kind: u16,
}

impl Site {
    pub(super) fn new(node: Node<'_>) -> Self {
        Self {
            start: node.start_byte(),
            end: node.end_byte(),
            kind: node.kind_id(),
        }
    }

    pub(super) fn node(self, root: Node<'_>) -> Result<Node<'_>> {
        let mut node = root.descendant_for_byte_range(self.start, self.end);
        while let Some(current) = node {
            if current.start_byte() != self.start || current.end_byte() != self.end {
                break;
            }
            if current.kind_id() == self.kind {
                return Ok(current);
            }
            node = current.parent();
        }
        Err(Unresolved::UnsupportedCandidate)
    }
}

#[derive(Default)]
struct Bindings {
    sites: Vec<Site>,
    namespace: Option<usize>,
    first_non_namespace: Option<usize>,
}

#[derive(Default)]
struct Namespace<'s> {
    names: BTreeMap<&'s str, Bindings>,
    qualified: BTreeMap<&'s str, Vec<Site>>,
    first_gap: Option<usize>,
}

pub(super) struct ScopeIndex<'s> {
    namespaces: Vec<Namespace<'s>>,
}

impl<'s> ScopeIndex<'s> {
    pub fn new(root: Node<'_>, source: &'s str) -> Self {
        let mut namespaces = vec![Namespace::default()];
        let mut pending = vec![(0, root)];
        while let Some((scope, body)) = pending.pop() {
            let mut nested = Vec::new();
            for item in children(body) {
                let Ok(names) = introduced_names(item, source) else {
                    namespaces[scope].first_gap.get_or_insert(item.start_byte());
                    continue;
                };
                if let Some((name, body)) = namespace_body(item, &names) {
                    let next = namespaces.len();
                    let binding = namespaces[scope].names.entry(name).or_default();
                    binding.sites.push(Site::new(item));
                    let child = *binding.namespace.get_or_insert(next);
                    if child == next {
                        namespaces.push(Namespace::default());
                    }
                    nested.push((child, body));
                } else {
                    let namespace = &mut namespaces[scope];
                    for name in names {
                        let binding = namespace.names.entry(name).or_default();
                        binding.sites.push(Site::new(item));
                        binding.first_non_namespace.get_or_insert(item.start_byte());
                    }
                    if index_qualified_ids(namespace, item, source).is_err() {
                        namespace.first_gap.get_or_insert(item.start_byte());
                    }
                }
            }
            // Reopened namespace bodies contribute names and gaps in source order.
            pending.extend(nested.into_iter().rev());
        }
        Self { namespaces }
    }
}

fn namespace_body<'tree, 's>(
    item: Node<'tree>,
    names: &[&'s str],
) -> Option<(&'s str, Node<'tree>)> {
    if item.kind() == "namespace_definition" {
        return Some((*names.first()?, item.child_by_field_name("body")?));
    }
    None
}

fn index_qualified_ids<'s>(
    namespace: &mut Namespace<'s>,
    item: Node<'_>,
    source: &'s str,
) -> Result<()> {
    if matches!(item.kind(), "declaration" | "function_definition") {
        for decl in item.children_by_field_name("declarator", &mut item.walk()) {
            if let Some(id) =
                declarator_id(decl)?.filter(|node| node.kind() == "qualified_identifier")
            {
                let mut last = id;
                while last.kind() == "qualified_identifier" {
                    last = field(last, "name")?;
                }
                if last.kind() == "identifier" {
                    let name = identifier(last, source)?;
                    namespace
                        .qualified
                        .entry(name)
                        .or_default()
                        .push(Site::new(id));
                }
            }
        }
    }
    Ok(())
}

pub(super) struct Scopes<'tree, 's> {
    root: Node<'tree>,
    index: &'tree ScopeIndex<'s>,
    pub source: &'s str,
    pub unit: &'s crate::frontend::preprocess::TranslationUnit,
}

#[derive(Clone, Copy)]
struct QueriedCall<'a, 's> {
    namespace: &'a [&'s str],
    name: &'s str,
}

impl<'tree, 's> Scopes<'tree, 's> {
    pub fn new(
        root: Node<'tree>,
        source: &'s str,
        index: &'tree ScopeIndex<'s>,
        unit: &'s crate::frontend::preprocess::TranslationUnit,
    ) -> Self {
        Self {
            root,
            index,
            source,
            unit,
        }
    }

    pub fn find(&self, scope: &[&'s str], name: &str, before: usize) -> Result<Vec<Node<'tree>>> {
        self.find_name(scope, name, before, None)
    }

    pub fn find_call(
        &self,
        scope: &[&'s str],
        name: &'s str,
        before: usize,
    ) -> Result<Vec<Node<'tree>>> {
        self.find_name(
            scope,
            name,
            before,
            Some(QueriedCall {
                namespace: scope,
                name,
            }),
        )
    }

    fn find_name(
        &self,
        scope: &[&'s str],
        name: &str,
        before: usize,
        call: Option<QueriedCall<'_, 's>>,
    ) -> Result<Vec<Node<'tree>>> {
        let mut namespace = &self.index.namespaces[0];
        for (depth, component) in scope.iter().enumerate() {
            self.check_namespace(namespace, before, &scope[..depth], call)?;
            let Some(binding) = visible_binding(namespace, component, before) else {
                return Ok(Vec::new());
            };
            if binding
                .first_non_namespace
                .is_some_and(|start| start < before)
            {
                return Err(Unresolved::UnsupportedCandidate);
            }
            let child = binding.namespace.ok_or(Unresolved::UnsupportedCandidate)?;
            namespace = &self.index.namespaces[child];
        }
        self.check_namespace(namespace, before, scope, call)?;
        let Some(binding) = visible_binding(namespace, name, before) else {
            return Ok(Vec::new());
        };
        let count = binding.sites.partition_point(|site| site.start < before);
        binding.sites[..count]
            .iter()
            .map(|site| site.node(self.root))
            .collect()
    }

    fn check_namespace(
        &self,
        namespace: &Namespace<'s>,
        before: usize,
        lexical: &[&'s str],
        call: Option<QueriedCall<'_, 's>>,
    ) -> Result<()> {
        if namespace.first_gap.is_some_and(|start| start < before) {
            return Err(Unresolved::UnsupportedCandidate);
        }
        if let Some(call) = call {
            if let Some(sites) = namespace.qualified.get(call.name) {
                for site in sites.iter().take_while(|site| site.start < before) {
                    self.check_qualified_declaration(site.node(self.root)?, lexical, call)?;
                }
            }
        }
        Ok(())
    }

    fn check_qualified_declaration(
        &self,
        id: Node<'_>,
        lexical: &[&'s str],
        call: QueriedCall<'_, 's>,
    ) -> Result<()> {
        let path = self.qualify(Name::parse(id, self.source)?, lexical, id.start_byte())?;
        let namespace = &path[..path.len() - 1];
        if namespace == call.namespace {
            // A redeclaration in this namespace can add defaults to the overload set.
            return Err(Unresolved::UnsupportedCandidate);
        }
        if let Some((owner, parent)) = namespace.split_last() {
            // An alias could still refer to the queried namespace. Looking up
            // its declaration also rejects aliases in the parent path.
            let definitions = self.find(parent, owner, id.start_byte())?;
            if definitions
                .iter()
                .any(|node| node.kind() == "namespace_alias_definition")
            {
                return Err(Unresolved::UnsupportedCandidate);
            }
        }
        Ok(())
    }

    /// Locate the first component where ordinary lexical lookup finds it.
    pub fn qualify(
        &self,
        name: Name<'s>,
        lexical: &[&'s str],
        before: usize,
    ) -> Result<Vec<&'s str>> {
        if name.absolute {
            return Ok(name.parts);
        }
        let first = name.parts[0];
        for depth in (0..=lexical.len()).rev() {
            let scope = &lexical[..depth];
            if !self.find(scope, first, before)?.is_empty() {
                let mut path = scope.to_vec();
                path.extend(name.parts);
                return Ok(path);
            }
        }
        Err(Unresolved::UnsupportedCandidate)
    }
}

fn visible_binding<'a>(
    namespace: &'a Namespace<'_>,
    name: &str,
    before: usize,
) -> Option<&'a Bindings> {
    let binding = namespace.names.get(name)?;
    (binding.sites.first()?.start < before).then_some(binding)
}
