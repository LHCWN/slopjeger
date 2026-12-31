use super::{
    finding, policy::ARCHITECTURE, role, ContextualFinding, Dependency, Fragment, ProjectReport,
};
use crate::config::Settings;
use crate::diagnostic::Location;
use serde::Serialize;
use std::collections::{BTreeMap, BTreeSet, VecDeque};

pub use super::policy::Relation;

#[derive(Clone, Debug, Eq, Ord, PartialEq, PartialOrd, Serialize)]
pub struct ObservedEdge {
    pub kind: Relation,
    pub site: Location,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub source_declaration: Option<Location>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub target_path: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub selected_declaration: Option<Location>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub origin: Vec<Location>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub candidates: Vec<Location>,
    pub resolution: &'static str,
}

#[derive(Debug, Serialize)]
pub struct Edge {
    #[serde(flatten)]
    pub observed: ObservedEdge,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub definition: Option<Location>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub internal_entry: Option<String>,
    pub contexts: BTreeSet<String>,
}

#[derive(Debug, Serialize)]
pub struct Cycle {
    pub components: Vec<String>,
    pub edges: Vec<usize>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub context: Option<String>,
}

#[derive(Clone, Copy, Debug)]
struct Arc {
    from: usize,
    to: usize,
    edge: usize,
}

#[derive(Debug)]
pub(super) struct Projection {
    arcs: Vec<Arc>,
    context: Option<String>,
}

pub(super) fn analyze(
    fragments: &[Fragment],
    settings: &Settings,
    selected: &BTreeSet<String>,
    report: &mut ProjectReport,
    findings: &mut Vec<ContextualFinding>,
    overlaps: &mut Vec<(String, Location)>,
) {
    let policy = &settings.active.architecture;
    let declarations = fragments.iter().flat_map(|fragment| &fragment.declarations);
    report.declarations = declarations
        .cloned()
        .collect::<BTreeSet<_>>()
        .into_iter()
        .collect();
    let mut definitions = BTreeMap::new();
    let mut selected_declarations = BTreeMap::new();
    for fragment in fragments {
        for declaration in &fragment.declarations {
            selected_declarations.insert((&fragment.entry, &declaration.site), declaration);
        }
        for definition in &fragment.definitions {
            for declaration in &definition.previous {
                definitions
                    .entry(declaration)
                    .or_insert_with(Vec::new)
                    .push((fragment, definition));
            }
        }
    }
    let mut observations = BTreeMap::new();
    for fragment in fragments {
        for edge in &fragment.edges {
            let mut internal = None;
            let definition = edge.selected_declaration.as_ref().and_then(|site| {
                let selected = selected_declarations.get(&(&fragment.entry, site))?;
                internal = selected.internal_entry.as_ref();
                let candidates = definitions.get(site)?;
                let mut candidates = candidates
                    .iter()
                    .filter(|(owner, definition)| {
                        selected.signature == definition.declaration.signature
                            && (owner.entry == fragment.entry
                                || internal.is_none()
                                    && definition.declaration.internal_entry.is_none()
                                    && definition.declaration.site.path == owner.entry)
                    })
                    .map(|(owner, definition)| {
                        (
                            &definition.declaration.site,
                            owner.entry == fragment.entry || definition.unconditional,
                        )
                    });
                let (first, mut compatible) = candidates.next()?;
                for (site, observed) in candidates {
                    if site != first {
                        return None;
                    }
                    compatible |= observed;
                }
                compatible.then_some(first)
            });
            let contexts = observations
                .entry((edge, definition, internal))
                .or_insert_with(BTreeSet::new);
            contexts.insert(&fragment.entry);
        }
    }
    let by_entry: BTreeMap<_, _> = fragments
        .iter()
        .map(|fragment| (&fragment.entry, fragment))
        .collect();
    let paths: BTreeMap<_, _> = fragments
        .iter()
        .flat_map(|fragment| &fragment.paths)
        .collect();
    let mut unconditional = Vec::new();
    let mut contextual = BTreeMap::<&str, (bool, Vec<Arc>)>::new();
    let mut finding_indices = BTreeMap::new();
    let component_ids: BTreeMap<_, _> = policy
        .components
        .iter()
        .enumerate()
        .map(|(index, component)| (component.name.as_str(), index))
        .collect();
    let mut path_components = BTreeMap::new();
    for ((edge, definition, internal), contexts) in observations {
        let index = report.edges.len();
        report.edges.push(Edge {
            observed: edge.clone(),
            definition: definition.cloned(),
            internal_entry: internal.cloned(),
            contexts: contexts.iter().map(|entry| (*entry).clone()).collect(),
        });
        let Some(target) = definition
            .map(|site| &site.path)
            .or(edge.target_path.as_ref())
        else {
            continue;
        };
        let [source_path, target_path] = [&edge.site.path, target].map(|path| paths[path]);
        if settings.components.adapters.includes(source_path)
            || settings.components.adapters.includes(target_path)
        {
            continue;
        }
        let [from, to] = [source_path, target_path].map(|path| {
            *path_components
                .entry(path)
                .or_insert_with(|| settings.components.component(path))
        });
        let (from, to) = match (from, to) {
            (Ok(Some(from)), Ok(Some(to))) if from != to => (from, to),
            (Err(()), _) | (_, Err(())) => {
                overlaps.extend(
                    contexts
                        .into_iter()
                        .map(|entry| (entry.clone(), edge.site.clone())),
                );
                continue;
            }
            _ => continue,
        };
        if settings.active.rules.contains_key(ARCHITECTURE)
            && selected.contains(&edge.site.path)
            && policy.forbidden_edges.iter().any(|denied| {
                component_ids[denied.from.as_str()] == from
                    && component_ids[denied.to.as_str()] == to
                    && denied.kinds.contains(&edge.kind)
            })
        {
            let mut witnesses = edge.origin.clone();
            witnesses.extend(
                edge.selected_declaration
                    .as_ref()
                    .map(|site| role(site, "selected_declaration")),
            );
            witnesses.extend(definition.map(|site| role(site, "selected_definition")));
            let from = &policy.components[from].name;
            let to = &policy.components[to].name;
            let identity = format!(
                "{}:{target}:{from}:{to}:{}",
                edge.kind.label(),
                definition
                    .or(edge.selected_declaration.as_ref())
                    .map_or(0, |site| site.range.start_byte)
            );
            let index = finding_indices
                .entry((&edge.site, identity.clone()))
                .or_insert_with(|| {
                    let index = findings.len();
                    findings.push(ContextualFinding {
                        finding: finding(
                            ARCHITECTURE,
                            &edge.site,
                            &identity,
                            vec![
                                format!("{}: {from} -> {to}", edge.kind.label()),
                                format!("Dependency target: {target}"),
                            ],
                            witnesses,
                            "high",
                        ),
                        dependency: Dependency {
                            relation: edge.kind,
                            target: target.clone(),
                            from_component: from.clone(),
                            to_component: to.clone(),
                        },
                        contexts: BTreeSet::new(),
                    });
                    index
                });
            findings[*index]
                .contexts
                .extend(contexts.iter().map(|entry| (*entry).clone()));
        }
        if policy.cycle_kinds.contains(&edge.kind) {
            let arc = Arc {
                from,
                to,
                edge: index,
            };
            let standalone = contexts
                .iter()
                .any(|entry| *entry == &edge.site.path && !by_entry[entry].conditional)
                && edge.origin.is_empty();
            if standalone {
                unconditional.push(arc);
            }
            for entry in contexts {
                let (depends_on_context, arcs) = contextual.entry(entry).or_default();
                *depends_on_context |= !standalone;
                arcs.push(arc);
            }
        }
    }
    let nodes = policy.components.len();
    let projections = std::iter::once(Projection {
        arcs: unconditional,
        context: None,
    })
    .chain(
        contextual
            .into_iter()
            .filter_map(|(entry, (needed, arcs))| {
                needed.then(|| Projection {
                    arcs,
                    context: Some(entry.to_owned()),
                })
            }),
    );
    let mut cycles = BTreeMap::new();
    for projection in projections {
        let (outgoing, groups, minima) = projection.graph(nodes);
        for cycle in witnesses(
            &outgoing,
            &groups,
            minima.into_iter().filter_map(|minimum| {
                outgoing[minimum]
                    .iter()
                    .copied()
                    .find(|arc| groups[arc.to] == groups[minimum])
            }),
        ) {
            cycles
                .entry(cycle)
                .or_insert_with(|| projection.context.clone());
        }
        if settings.active.rules.contains_key(super::policy::NEW_CYCLE) {
            report.history.projections.push(projection);
        }
    }
    for ((components, edges), context) in cycles {
        report.cycles.push(Cycle {
            components: components
                .into_iter()
                .map(|node| policy.components[node].name.clone())
                .collect(),
            edges,
            context,
        });
    }
}

impl Projection {
    fn graph(&self, nodes: usize) -> (Vec<Vec<Arc>>, Vec<usize>, Vec<usize>) {
        let mut outgoing = vec![Vec::new(); nodes];
        let mut incoming = vec![Vec::new(); nodes];
        for &arc in &self.arcs {
            outgoing[arc.from].push(arc);
            incoming[arc.to].push(arc.from);
        }
        let (groups, minima) = components(&outgoing, &incoming);
        (outgoing, groups, minima)
    }
}

// Both DFS passes use explicit stacks so long chains do not consume the call stack.
fn components(outgoing: &[Vec<Arc>], incoming: &[Vec<usize>]) -> (Vec<usize>, Vec<usize>) {
    let nodes = outgoing.len();
    let mut seen = vec![false; nodes];
    let mut order = Vec::with_capacity(nodes);
    for first in 0..nodes {
        if seen[first] || outgoing[first].is_empty() {
            continue;
        }
        seen[first] = true;
        let mut pending = vec![(first, 0)];
        while let Some((node, next)) = pending.last_mut() {
            if let Some(arc) = outgoing[*node].get(*next) {
                *next += 1;
                if !std::mem::replace(&mut seen[arc.to], true) {
                    pending.push((arc.to, 0));
                }
            } else {
                order.push(*node);
                pending.pop();
            }
        }
    }
    let mut groups = vec![usize::MAX; nodes];
    let mut minima = Vec::new();
    for first in order.into_iter().rev() {
        if groups[first] != usize::MAX {
            continue;
        }
        groups[first] = first;
        let mut pending = vec![first];
        let mut minimum = first;
        while let Some(node) = pending.pop() {
            minimum = minimum.min(node);
            for &from in &incoming[node] {
                if groups[from] == usize::MAX {
                    groups[from] = first;
                    pending.push(from);
                }
            }
        }
        minima.push(minimum);
    }
    (groups, minima)
}

fn witnesses(
    outgoing: &[Vec<Arc>],
    groups: &[usize],
    initial_arcs: impl Iterator<Item = Arc>,
) -> BTreeSet<(Vec<usize>, Vec<usize>)> {
    let mut cycles = BTreeSet::new();
    let mut predecessor = vec![None::<Arc>; outgoing.len()];
    for initial in initial_arcs {
        let first = groups[initial.from];
        let mut queue = VecDeque::from([initial.to]);
        predecessor[initial.to] = Some(initial);
        while let Some(node) = queue.pop_front() {
            if node == initial.from {
                break;
            }
            for &arc in &outgoing[node] {
                if groups[arc.to] == first && predecessor[arc.to].is_none() {
                    predecessor[arc.to] = Some(arc);
                    queue.push_back(arc.to);
                }
            }
        }
        let mut steps = Vec::new();
        let mut components = vec![initial.from];
        let mut node = initial.from;
        loop {
            let arc = predecessor[node].expect("SCC contains a return path");
            steps.push(arc.edge);
            components.push(arc.from);
            if arc.from == initial.from {
                break;
            }
            node = arc.from;
        }
        steps.reverse();
        components.reverse();
        cycles.insert((components, steps));
    }
    cycles
}

pub(super) fn new_cycles(
    base: &ProjectReport,
    current: &ProjectReport,
    settings: &Settings,
    covered: impl Fn(&str) -> bool,
    selected: impl Fn(&str) -> bool,
) -> Vec<(crate::diagnostic::Finding, BTreeSet<String>)> {
    use super::policy::NEW_CYCLE;

    if base.history.projections.is_empty() {
        return Vec::new();
    }
    let policy = &settings.active.architecture;
    let nodes = policy.components.len();
    let old_pairs: BTreeSet<_> = base
        .history
        .projections
        .iter()
        .flat_map(|projection| projection.arcs.iter().map(|arc| (arc.from, arc.to)))
        .collect();
    let old_groups: BTreeSet<_> = base
        .history
        .projections
        .iter()
        .filter(|projection| !projection.arcs.is_empty())
        .map(|projection| projection.graph(nodes).1)
        .collect();
    let mut cycles = BTreeMap::<_, BTreeSet<_>>::new();
    for projection in &current.history.projections {
        if projection
            .context
            .as_deref()
            .is_some_and(|path| !covered(path))
        {
            continue;
        }
        let projection = Projection {
            arcs: projection
                .arcs
                .iter()
                .copied()
                .filter(|arc| {
                    let edge = &current.edges[arc.edge];
                    covered(&edge.observed.site.path)
                        && edge.observed.origin.iter().all(|site| covered(&site.path))
                        && edge
                            .definition
                            .as_ref()
                            .or(edge.observed.selected_declaration.as_ref())
                            .is_none_or(|site| covered(&site.path))
                        && edge.observed.target_path.as_deref().is_none_or(&covered)
                })
                .collect(),
            context: projection.context.clone(),
        };
        let (outgoing, groups, _) = projection.graph(nodes);
        let mut closing = BTreeMap::new();
        for &arc in &projection.arcs {
            if groups[arc.from] == groups[arc.to]
                && selected(&current.edges[arc.edge].observed.site.path)
                && !old_pairs.contains(&(arc.from, arc.to))
                && !old_groups
                    .iter()
                    .any(|old| old[arc.from] != usize::MAX && old[arc.from] == old[arc.to])
            {
                closing.entry(groups[arc.from]).or_insert(arc);
            }
        }
        for (components, edges) in witnesses(&outgoing, &groups, closing.into_values()) {
            cycles
                .entry((components, edges))
                .or_default()
                .insert(projection.context.clone());
        }
    }
    cycles
        .into_iter()
        .map(|((components, edges), contexts)| {
            let primary = &current.edges[edges[0]].observed;
            let names = components
                .iter()
                .map(|&node| policy.components[node].name.as_str())
                .collect::<Vec<_>>()
                .join(" -> ");
            let mut evidence = vec![format!("Component cycle: {names}")];
            if let Some(Some(entry)) = contexts.first() {
                evidence.push(format!("Edges observed together in {entry}."));
            }
            let mut related = primary.origin.clone();
            for &index in &edges[1..] {
                let edge = &current.edges[index].observed;
                related.push(role(&edge.site, "cycle_edge"));
                related.extend(edge.origin.clone());
            }
            let finding = finding(
                NEW_CYCLE,
                &primary.site,
                &format!("{names}:{edges:?}"),
                evidence,
                related,
                "high",
            );
            let entries = contexts
                .into_iter()
                .map(|entry| entry.unwrap_or_else(|| finding.path.clone()))
                .collect();
            (finding, entries)
        })
        .collect()
}
