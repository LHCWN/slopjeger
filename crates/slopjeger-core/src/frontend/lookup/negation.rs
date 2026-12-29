use super::scope::{children, field, identifier, Scopes};
use crate::frontend::descendants;
use std::collections::BTreeMap;
use tree_sitter::Node;

/// For a nondependent guard in a global function, ordinary lookup can see
/// global and block declarations. ADL can also see declarations associated
/// with the result carrier and its template arguments.
pub(super) struct Negations<'s> {
    namespaces: BTreeMap<Vec<&'s str>, usize>,
    blocks: BTreeMap<usize, usize>,
    first_namespace_op: usize,
    first_unknown_op: usize,
}

impl<'s> Negations<'s> {
    pub fn new(root: Node<'_>, source: &'s str) -> Self {
        let mut index = Self {
            namespaces: BTreeMap::new(),
            blocks: BTreeMap::new(),
            first_namespace_op: usize::MAX,
            first_unknown_op: usize::MAX,
        };
        for operator in descendants(root).filter(|node| {
            node.kind() == "operator_name"
                && node
                    .children(&mut node.walk())
                    .any(|part| matches!(part.kind(), "!" | "not"))
        }) {
            let mut name = operator;
            while let Some(parent) = name.parent() {
                if parent.kind() == "parenthesized_declarator" {
                    name = parent;
                } else {
                    break;
                }
            }
            // Qualified declarations redeclare an entity in another scope.
            // Its original declaration supplies the visibility information.
            let Some(declarator) = name.parent().filter(|parent| {
                parent.kind() == "function_declarator"
                    && parent.child_by_field_name("declarator") == Some(name)
            }) else {
                continue;
            };
            let position = operator.start_byte();
            let mut parents = std::iter::successors(declarator.parent(), Node::parent);
            let mut namespaces = Vec::new();
            let mut block = None;
            for ancestor in &mut parents {
                match ancestor.kind() {
                    "compound_statement" => {
                        block = Some(ancestor.start_byte());
                        break;
                    }
                    "namespace_definition" => namespaces.push(ancestor),
                    _ => {}
                }
            }
            if let Some(block) = block {
                index.blocks.entry(block).or_insert(position);
            } else if let Some(path) = namespace_path(namespaces, source) {
                index.namespaces.entry(path).or_insert(position);
                index.first_namespace_op = index.first_namespace_op.min(position);
            } else {
                index.first_unknown_op = index.first_unknown_op.min(position);
            }
        }
        index
    }

    pub fn may_apply(
        &self,
        scopes: &Scopes<'_, '_>,
        body: Node<'_>,
        before: usize,
        result: &str,
    ) -> bool {
        if self.first_unknown_op < before
            || self
                .blocks
                .get(&body.start_byte())
                .is_some_and(|&at| at < before)
            || self.visible_in(&[], before)
        {
            return true;
        }
        if self.first_namespace_op >= before {
            return false;
        }

        // The lookup's canonical spelling contains only qualified class names,
        // the supported standard templates and primitive arguments.
        for name in result
            .trim_end_matches(" const")
            .split(['<', '>', ',', ' '])
            .filter(|name| !matches!(*name, "" | "void" | "int" | "char" | "bool"))
        {
            let path: Vec<_> = name.split("::").collect();
            let (name, namespace) = path.split_last().expect("nonempty type name");
            if self.visible_in(namespace, before) {
                return true;
            }
            // Base classes can add associated namespaces. Leave those cases
            // uncertain when another earlier operator could participate.
            let Ok(declarations) = scopes.find(namespace, name, before) else {
                return true;
            };
            let [record] = declarations.as_slice() else {
                return true;
            };
            let record = if record.kind() == "template_declaration" {
                children(*record).last().copied()
            } else {
                Some(*record)
            };
            if record.is_none_or(|record| {
                field(record, "body").is_err()
                    || children(record)
                        .iter()
                        .any(|part| part.kind() == "base_class_clause")
            }) {
                return true;
            }
        }
        false
    }

    fn visible_in(&self, namespace: &[&str], before: usize) -> bool {
        self.namespaces
            .get(namespace)
            .is_some_and(|&position| position < before)
    }
}

fn namespace_path<'s>(ancestors: Vec<Node<'_>>, source: &'s str) -> Option<Vec<&'s str>> {
    let mut path = Vec::new();
    for namespace in ancestors.into_iter().rev() {
        let Some(name) = namespace.child_by_field_name("name") else {
            // The implicit using-directive of an unnamed namespace can
            // expose its declarations in the enclosing scope.
            continue;
        };
        if name.kind() == "nested_namespace_specifier" {
            for component in children(name) {
                path.push(identifier(component, source).ok()?);
            }
        } else {
            path.push(identifier(name, source).ok()?);
        }
    }
    Some(path)
}
