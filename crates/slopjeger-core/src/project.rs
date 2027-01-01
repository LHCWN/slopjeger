mod architecture;
mod clones;
mod conventions;
pub(crate) mod history;
pub(crate) mod policy;

use crate::config::{digest, Settings};
use crate::diagnostic::{Finding, Location, ReportError, Suppression};
use crate::frontend::lookup::{Lookup, Signature, Unresolved};
use crate::frontend::preprocess::{Origin, TranslationUnit};
use crate::source::display_path;
use policy::Enabled;
use serde::Serialize;
use std::collections::{BTreeMap, BTreeSet};
use std::path::PathBuf;
use tree_sitter::Node;

pub use architecture::{Cycle, Edge, ObservedEdge, Relation};
pub use conventions::{Carrier, Cohort};

#[derive(Debug, Default, Serialize)]
pub struct ProjectReport {
    pub complete: bool,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub declarations: Vec<Declaration>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub observed_declarations: Vec<ObservedDeclaration>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub edges: Vec<Edge>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub cycles: Vec<Cycle>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub cohorts: Vec<Cohort>,
    #[serde(skip)]
    history: history::Facts,
}

#[derive(Clone, Debug, Eq, Ord, PartialEq, PartialOrd, Serialize)]
pub struct Declaration {
    pub signature: Signature,
    pub site: Location,
    pub definition: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub internal_entry: Option<String>,
}

/// A declaration spelling observed with incomplete preprocessing evidence.
#[derive(Clone, Debug, Eq, Ord, PartialEq, PartialOrd, Serialize)]
pub struct ObservedDeclaration {
    pub name: String,
    pub site: Location,
    pub definition: bool,
}

#[derive(Default)]
pub(crate) struct Fragment {
    entry: String,
    conditional: bool,
    paths: BTreeMap<String, PathBuf>,
    declarations: Vec<Declaration>,
    observed_declarations: Vec<ObservedDeclaration>,
    definitions: Vec<Definition>,
    edges: Vec<architecture::ObservedEdge>,
    clones: Vec<clones::Body>,
    helper_definitions: Vec<String>,
    operations: Vec<conventions::Operation>,
    pub issues: Vec<(&'static str, Location)>,
    pub architecture_comments: Vec<Result<Suppression, ReportError>>,
    pub parsed_cleanly: bool,
    pub recovered: bool,
}

pub(crate) struct ContextualFinding {
    pub finding: Finding,
    pub dependency: Dependency,
    pub contexts: BTreeSet<String>,
}

#[derive(Debug)]
pub(crate) struct Dependency {
    pub relation: Relation,
    pub target: String,
    pub from_component: String,
    pub to_component: String,
}

pub(crate) struct Analysis {
    pub report: ProjectReport,
    pub findings: Vec<Finding>,
    pub architecture: Vec<ContextualFinding>,
    pub overlaps: Vec<(String, Location)>,
}

struct Definition {
    declaration: Declaration,
    previous: Vec<Location>,
    unconditional: bool,
}

pub(crate) type Locate<'a> = dyn FnMut(&Origin) -> Option<(Location, Vec<Location>)> + 'a;

pub(crate) fn extract(
    unit: &TranslationUnit,
    lookup: &Lookup<'_>,
    settings: &Settings,
    enabled: Enabled,
    locate: &mut Locate<'_>,
) -> Fragment {
    let mut fragment = Fragment {
        entry: display_path(&unit.entry),
        conditional: !unit.arms.is_empty(),
        parsed_cleanly: unit.is_complete() && !lookup.tree().root_node().has_error(),
        recovered: !unit.is_complete(),
        ..Fragment::default()
    };
    if enabled.architecture {
        fragment
            .paths
            .insert(fragment.entry.clone(), unit.entry.clone());
        for include in &unit.includes {
            let target = display_path(&include.target);
            fragment
                .paths
                .insert(target.clone(), include.target.clone());
            let origin = Origin {
                spelling: Some(include.literal.clone()),
                expansion: None,
            };
            if let Some((site, _)) = locate(&origin) {
                fragment.edges.push(architecture::ObservedEdge {
                    kind: Relation::Include,
                    site,
                    source_declaration: None,
                    target_path: Some(target),
                    selected_declaration: None,
                    origin: Vec::new(),
                    candidates: Vec::new(),
                    resolution: "resolved",
                });
            }
        }
    }
    let symbol_edges = enabled.architecture
        && (settings.active.rules.contains_key(policy::ARCHITECTURE)
            || settings
                .active
                .architecture
                .cycle_kinds
                .iter()
                .any(|kind| *kind != Relation::Include));
    if fragment.recovered {
        collect_recovered_declarations(&mut fragment, unit, lookup, symbol_edges, locate);
    }
    let symbol_edges = symbol_edges && !fragment.recovered;
    if !symbol_edges && !enabled.clones && !enabled.conventions {
        return fragment;
    }
    for function in lookup.project_functions(enabled.conventions || enabled.new_helper) {
        let body = function.item.child_by_field_name("body");
        let end = if body.is_some() {
            function.declarator.end_byte()
        } else {
            function.item.end_byte()
        };
        let declaration_origin = unit.origin(function.item.start_byte()..end);
        let origin = declaration_origin
            .clone()
            .or_else(|| unit.origin(function.name_node.byte_range()));
        let Some(origin) = origin else { continue };
        if !enabled.architecture
            && (body.is_none()
                || origin
                    .spelling
                    .as_ref()
                    .is_none_or(|span| span.path.as_ref() != unit.entry))
        {
            continue;
        }
        let Some((site, _)) = locate(&origin) else {
            continue;
        };
        let selected_definition = body.is_some() && site.path == fragment.entry;
        let in_family = enabled.conventions
            && selected_definition
            && settings.families.iter().any(|family| {
                family.paths.includes(&unit.entry)
                    && family.operations.contains(&function.name)
                    && !family.adapters.includes(&unit.entry)
            });
        let index_function = symbol_edges && function.parameters.is_some();
        let signature = (function.parameters.is_some()
            && (index_function || in_family || enabled.clones && selected_definition))
            .then(|| lookup.project_signature(&function).ok())
            .flatten();
        if index_function {
            if let Some((signature, (internal, previous))) =
                signature.as_ref().and_then(|signature| {
                    lookup
                        .project_declarations(&function, signature)
                        .ok()
                        .map(|identity| (signature, identity))
                })
            {
                let declaration = Declaration {
                    signature: signature.clone(),
                    site: site.clone(),
                    definition: body.is_some(),
                    internal_entry: internal.then(|| fragment.entry.clone()),
                };
                if let Some(body) = body.filter(|_| declaration_origin.is_some()) {
                    let previous = previous
                        .iter()
                        .filter_map(|origin| locate(origin).map(|(site, _)| site))
                        .collect();
                    // Conditions inside a body can change its implementation
                    // without controlling whether the definition exists.
                    let unconditional = unit
                        .is_unconditional_entry_spelling(function.item.start_byte()..end)
                        && body.child(0).is_some_and(|open| {
                            unit.is_unconditional_entry_spelling(open.byte_range())
                        })
                        && body
                            .child(body.child_count().saturating_sub(1))
                            .is_some_and(|close| {
                                unit.is_unconditional_entry_spelling(close.byte_range())
                            });
                    fragment.definitions.push(Definition {
                        declaration: declaration.clone(),
                        previous,
                        unconditional,
                    });
                }
                if declaration_origin.is_some() {
                    fragment.declarations.push(declaration);
                }
            }
            if declaration_origin.is_none() {
                fragment
                    .issues
                    .push(("unmapped_project_origin", site.clone()));
            }
            for ty in std::iter::once(function.item)
                .chain(function.parameters.iter().flatten().copied())
                .filter_map(|node| node.child_by_field_name("type"))
                .filter(|ty| matches!(ty.kind(), "type_identifier" | "qualified_identifier"))
            {
                let mut last = ty;
                while let Some(name) = last
                    .child_by_field_name("name")
                    .filter(|_| last.kind() == "qualified_identifier")
                {
                    last = name;
                }
                if last.kind() == "template_type" {
                    continue;
                }
                fragment.edge(
                    Relation::TypeUse,
                    ty,
                    &site,
                    lookup.project_record(ty, &function.namespace),
                    unit,
                    locate,
                );
            }
        }
        let Some(body) = body else { continue };
        if index_function {
            collect_uses(&mut fragment, body, &site, unit, lookup, locate);
        }
        if !selected_definition {
            continue;
        }
        let stable = !fragment.recovered
            && (enabled.new_helper || enabled.strategy_drift)
            && declaration_origin
                .as_ref()
                .is_some_and(|origin| origin.expansion.is_none())
            && unit.is_unconditional_entry_spelling(function.item.start_byte()..end);
        if enabled.clones {
            if enabled.new_helper && !fragment.recovered {
                fragment.helper_definitions.push(function.name.clone());
            }
            if let (Some(signature), Some(params)) = (&signature, &function.parameters) {
                let stable_body = stable
                    && enabled.new_helper
                    && unit.is_unconditional_entry_spelling(body.byte_range());
                match clones::normalize(body, params, signature, unit, lookup, site.clone()) {
                    Some(Ok(mut body)) => {
                        body.stable = stable_body;
                        body.recovered = fragment.recovered;
                        fragment.clones.push(body);
                    }
                    Some(Err(call)) if !fragment.recovered => {
                        let location = unit
                            .origin(call.byte_range())
                            .and_then(|origin| locate(&origin).map(|(site, _)| site))
                            .unwrap_or_else(|| site.clone());
                        fragment.issues.push(("unresolved_clone_callee", location));
                    }
                    Some(Err(_)) | None => {}
                }
            }
        }
        if in_family && !body.has_error() {
            let carrier = if fragment.recovered
                || crate::frontend::descendants(body).any(|node| node.kind() == "throw_statement")
            {
                None
            } else {
                signature
                    .as_ref()
                    .and_then(|signature| conventions::carrier(signature, settings))
            };
            fragment.operations.push(conventions::Operation {
                name: function.name,
                path: unit.entry.clone(),
                carrier,
                site,
                parameters: signature
                    .filter(|_| !fragment.recovered)
                    .map(|signature| signature.parameters),
                stable,
            });
        }
    }
    fragment
}

fn collect_recovered_declarations(
    fragment: &mut Fragment,
    unit: &TranslationUnit,
    lookup: &Lookup<'_>,
    symbol_edges: bool,
    locate: &mut Locate<'_>,
) {
    let mut pending = vec![lookup.tree().root_node()];
    while let Some(node) = pending.pop() {
        if node.kind() == "compound_statement" {
            continue;
        }
        pending.extend(node.named_children(&mut node.walk()));
        if !matches!(
            node.kind(),
            "function_definition" | "declaration" | "field_declaration"
        ) {
            continue;
        }
        let mut cursor = node.walk();
        for declarator in node.children_by_field_name("declarator", &mut cursor) {
            let mut function = declarator;
            while matches!(
                function.kind(),
                "pointer_declarator" | "reference_declarator"
            ) {
                let Some(inner) = function.child_by_field_name("declarator") else {
                    break;
                };
                function = inner;
            }
            if function.kind() != "function_declarator" || function.has_error() {
                continue;
            }
            let Some(name) = function.child_by_field_name("declarator").filter(|name| {
                matches!(
                    name.kind(),
                    "identifier"
                        | "field_identifier"
                        | "qualified_identifier"
                        | "destructor_name"
                        | "operator_name"
                )
            }) else {
                continue;
            };
            let origin = unit
                .origin(node.start_byte()..declarator.end_byte())
                .or_else(|| unit.origin(name.byte_range()));
            let Some(origin) = origin.filter(|origin| {
                origin
                    .spelling
                    .as_ref()
                    .is_some_and(|span| span.path.as_ref() == unit.entry)
            }) else {
                continue;
            };
            let Some((site, _)) = locate(&origin) else {
                continue;
            };
            let body = node.child_by_field_name("body");
            if let Some(body) = body.filter(|_| symbol_edges) {
                collect_uses(fragment, body, &site, unit, lookup, locate);
            }
            fragment.observed_declarations.push(ObservedDeclaration {
                name: unit.text()[name.byte_range()].to_owned(),
                site,
                definition: body.is_some(),
            });
        }
    }
}

fn collect_uses(
    fragment: &mut Fragment,
    body: Node<'_>,
    source: &Location,
    unit: &TranslationUnit,
    lookup: &Lookup<'_>,
    locate: &mut Locate<'_>,
) {
    // Nested callable bodies have their own lookup context.
    let mut pending = vec![body];
    while let Some(node) = pending.pop() {
        if node.is_error()
            || matches!(
                node.kind(),
                "lambda_expression"
                    | "function_definition"
                    | "class_specifier"
                    | "struct_specifier"
                    | "decltype"
                    | "type_descriptor"
                    | "sizeof_expression"
                    | "alignof_expression"
                    | "noexcept_expression"
                    | "requires_expression"
                    | "typeid_expression"
            )
        {
            continue;
        }
        pending.extend(node.named_children(&mut node.walk()));
        if node.has_error() {
            continue;
        }
        if node.kind() == "call_expression" {
            let target = if fragment.recovered {
                Err(Unresolved::UnsupportedCandidate)
            } else if lookup.absolute_nullary_name(node).is_some() {
                lookup.resolve_absolute_nullary(node)
            } else {
                lookup.resolve_discarded_call(node)
            };
            fragment.edge(
                Relation::DirectCall,
                node,
                source,
                target.map(|call| call.declaration.origin),
                unit,
                locate,
            );
        }
        if node.kind() == "pointer_expression"
            && node
                .child_by_field_name("operator")
                .is_some_and(|operator| operator.kind() == "&")
            && node
                .child_by_field_name("argument")
                .is_some_and(|name| name.kind() == "qualified_identifier")
        {
            fragment.edge(
                Relation::FunctionReference,
                node,
                source,
                if fragment.recovered {
                    Err(Unresolved::UnsupportedCandidate)
                } else {
                    lookup.project_reference(node)
                },
                unit,
                locate,
            );
        }
    }
}

impl Fragment {
    pub fn entry(&self) -> &str {
        &self.entry
    }

    fn edge(
        &mut self,
        kind: Relation,
        node: Node<'_>,
        source: &Location,
        target: Result<Origin, Unresolved>,
        unit: &TranslationUnit,
        locate: &mut Locate<'_>,
    ) {
        let Some((site, mut origin)) = unit
            .origin(node.byte_range())
            .and_then(|origin| locate(&origin))
        else {
            let location = node
                .child(0)
                .and_then(|first| unit.origin(first.byte_range()))
                .and_then(|origin| locate(&origin).map(|(site, _)| site))
                .unwrap_or_else(|| source.clone());
            if !self.recovered {
                self.issues.push(("unmapped_project_origin", location));
            }
            return;
        };
        let mut candidates = Vec::new();
        let (resolution, selected_declaration) =
            match target {
                Ok(declaration) => match locate(&declaration) {
                    Some((site, extra)) => {
                        origin.extend(extra);
                        ("resolved", Some(site))
                    }
                    None => ("unresolved", None),
                },
                Err(Unresolved::Candidates(declarations)) => {
                    candidates.extend(declarations.iter().filter_map(|declaration| {
                        locate(&declaration.origin).map(|(site, _)| site)
                    }));
                    candidates.sort_unstable();
                    candidates.dedup();
                    ("candidate", None)
                }
                Err(_) => ("unresolved", None),
            };
        if resolution != "resolved" && !self.recovered {
            self.issues.push(("unresolved_project_edge", site.clone()));
        }
        self.edges.push(architecture::ObservedEdge {
            kind,
            site,
            source_declaration: Some(source.clone()),
            target_path: selected_declaration.as_ref().map(|site| site.path.clone()),
            selected_declaration,
            origin,
            candidates,
            resolution,
        });
    }
}

pub(crate) fn finish(
    mut fragments: Vec<Fragment>,
    settings: &Settings,
    enabled: Enabled,
    complete: bool,
    family_complete: &[bool],
    selected: &BTreeSet<String>,
) -> Analysis {
    let mut report = ProjectReport {
        complete,
        observed_declarations: fragments
            .iter()
            .flat_map(|fragment| &fragment.observed_declarations)
            .cloned()
            .collect::<BTreeSet<_>>()
            .into_iter()
            .collect(),
        ..ProjectReport::default()
    };
    let mut findings = Vec::new();
    let mut architecture = Vec::new();
    let mut overlaps = Vec::new();
    if enabled.architecture {
        architecture::analyze(
            &fragments,
            settings,
            selected,
            &mut report,
            &mut architecture,
            &mut overlaps,
        );
    }
    if settings.active.rules.contains_key(policy::CLONES) {
        findings.extend(clones::groups(
            fragments.iter().flat_map(|fragment| &fragment.clones),
            digest,
        ));
    }
    report.complete &= overlaps.is_empty();
    if enabled.conventions {
        conventions::analyze(
            fragments.iter().flat_map(|fragment| &fragment.operations),
            settings,
            family_complete,
            &mut report,
            &mut findings,
        );
    }
    if enabled.new_helper {
        for fragment in &mut fragments {
            report.history.helpers.append(&mut fragment.clones);
            report
                .history
                .helper_definitions
                .append(&mut fragment.helper_definitions);
        }
    }
    if enabled.strategy_drift {
        report.history.operations = fragments
            .into_iter()
            .flat_map(|fragment| fragment.operations)
            .collect();
    }
    Analysis {
        report,
        findings,
        architecture,
        overlaps,
    }
}

pub(crate) fn finding(
    id: &'static str,
    primary: &Location,
    identity: &str,
    evidence: Vec<String>,
    related_locations: Vec<Location>,
    confidence: &'static str,
) -> Finding {
    let rule = crate::rules::get(id).expect("registered project rule");
    Finding {
        rule_id: id,
        rule_version: rule.version,
        severity: rule.severity,
        confidence,
        blocking: false,
        path: primary.path.clone(),
        range: primary.range.clone(),
        message: rule.description,
        evidence,
        related_locations,
        base_locations: Vec::new(),
        suggestion: rule.suggestion,
        legitimate_if: rule.legitimate_if,
        fingerprint: digest(
            format!(
                "{}:{}:{id}:{}:{}:{identity}",
                primary.path, rule.version, primary.range.start_byte, primary.range.end_byte
            )
            .as_bytes(),
        ),
    }
}

fn role(site: &Location, role: &'static str) -> Location {
    Location {
        role: Some(role),
        ..site.clone()
    }
}
