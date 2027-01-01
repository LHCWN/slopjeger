use super::{
    architecture,
    clones::Body,
    conventions::{Carrier, Operation},
    finding, policy, role, ProjectReport,
};
use crate::config::Settings;
use crate::diagnostic::{Finding, Location, Relation, Report};
use std::collections::{BTreeMap, BTreeSet};

#[derive(Debug, Default)]
pub(super) struct Facts {
    pub projections: Vec<architecture::Projection>,
    pub helpers: Vec<Body>,
    pub helper_definitions: Vec<String>,
    pub operations: Vec<Operation>,
}

pub(crate) fn compare(
    base_report: &Report,
    current_report: &Report,
    settings: &Settings,
    paired: &BTreeMap<&str, &str>,
    unambiguous: impl Fn(&str) -> bool,
    selected: impl Fn(&str) -> bool,
) -> Vec<(Finding, BTreeSet<String>)> {
    let (Some(base), Some(current)) = (&base_report.project, &current_report.project) else {
        return Vec::new();
    };
    let mut findings = Vec::new();
    if settings.active.rules.contains_key(policy::NEW_CYCLE)
        && base_report.coverage.scope == "project"
    {
        let include_only = settings
            .active
            .architecture
            .cycle_kinds
            .iter()
            .all(|kind| *kind == Relation::Include);
        let graph_gap = |reason| {
            reason != "conditional_source"
                && reason != "unresolved_clone_callee"
                && !(include_only
                    && matches!(
                        reason,
                        "parse_error" | "unresolved_project_edge" | "unmapped_project_origin"
                    ))
        };
        if !base_report
            .coverage
            .issues
            .iter()
            .any(|issue| graph_gap(issue.reason))
        {
            findings.extend(architecture::new_cycles(
                base,
                current,
                settings,
                |path| unambiguous(path) && covered(current_report, path, graph_gap),
                selected,
            ));
        }
    }
    let production_complete = |report: &Report| {
        report.coverage.scope == "project"
            && !report.coverage.issues.iter().any(|issue| {
                !matches!(
                    issue.reason,
                    "conditional_source"
                        | "unresolved_clone_callee"
                        | "unresolved_project_edge"
                        | "unmapped_project_origin"
                        | "ambiguous_component"
                ) && !issue.test_path
            })
    };
    if settings.active.rules.contains_key(policy::NEW_HELPER)
        && production_complete(base_report)
        && production_complete(current_report)
    {
        findings.extend(
            new_helpers(&base.history, &current.history, paired, &unambiguous)
                .into_iter()
                .map(|finding| (finding, BTreeSet::new())),
        );
    }
    if settings.active.rules.contains_key(policy::STRATEGY_DRIFT) {
        findings.extend(
            strategy_drift(base, current, settings, paired, &|path| {
                unambiguous(path)
                    && covered(current_report, path, |reason| {
                        reason != "conditional_source"
                    })
            })
            .into_iter()
            .map(|finding| (finding, BTreeSet::new())),
        );
    }
    findings
}

fn covered(report: &Report, path: &str, relevant: impl Fn(&'static str) -> bool) -> bool {
    !report.coverage.issues.iter().any(|issue| {
        relevant(issue.reason)
            && (issue.path == "."
                || issue.path == path
                || path
                    .strip_prefix(&issue.path)
                    .is_some_and(|rest| rest.starts_with('/')))
    })
}

fn names(definitions: &[String]) -> BTreeMap<&str, usize> {
    let mut counts = BTreeMap::new();
    for name in definitions {
        *counts.entry(name.as_str()).or_default() += 1;
    }
    counts
}

fn same_file(old: &Location, current: &Location, paired: &BTreeMap<&str, &str>) -> bool {
    paired.get(current.path.as_str()).copied() == Some(old.path.as_str())
}

fn new_helpers(
    base: &Facts,
    current: &Facts,
    paired: &BTreeMap<&str, &str>,
    covered: &impl Fn(&str) -> bool,
) -> Vec<Finding> {
    let old_names = names(&base.helper_definitions);
    let new_names = names(&current.helper_definitions);
    let mut by_body = BTreeMap::<_, Vec<_>>::new();
    for body in &base.helpers {
        by_body.entry(body.bytes.as_slice()).or_default().push(body);
    }
    let current_by_name: BTreeMap<_, _> = current
        .helpers
        .iter()
        .filter(|body| body.stable && new_names.get(body.name.as_str()) == Some(&1))
        .map(|body| (body.name.as_str(), body))
        .collect();
    let mut findings = Vec::new();
    let mut verified_groups = BTreeMap::new();
    for helper in current_by_name
        .values()
        .filter(|body| !old_names.contains_key(body.name.as_str()))
    {
        if !covered(&helper.site.path) {
            continue;
        }
        let Some(originals) = by_body.get(helper.bytes.as_slice()) else {
            continue;
        };
        let Some(original) = *verified_groups
            .entry(helper.bytes.as_slice())
            .or_insert_with(|| {
                // An original without a confirmed counterpart could be the candidate itself.
                let mut representative: Option<&Body> = None;
                for &old in originals {
                    let new = current_by_name.get(old.name.as_str())?;
                    if !old.stable
                        || old_names[old.name.as_str()] != 1
                        || old.bytes != new.bytes
                        || !same_file(&old.site, &new.site, paired)
                        || !covered(&new.site.path)
                    {
                        return None;
                    }
                    if representative.is_none_or(|prior| old.site < prior.site) {
                        representative = Some(old);
                    }
                }
                representative
            })
        else {
            continue;
        };
        let mut result = finding(
            policy::NEW_HELPER,
            &helper.site,
            &original.name,
            vec![format!(
                "The normalized body matches {} in the base and worktree.",
                original.name
            )],
            vec![role(
                &current_by_name[original.name.as_str()].site,
                "clone_member",
            )],
            "high",
        );
        result
            .base_locations
            .push(role(&original.site, "original_helper"));
        findings.push(result);
    }
    findings
}

fn family_members<'a>(
    facts: &'a Facts,
    family: &policy::FamilyPaths,
) -> BTreeMap<&'a str, Vec<&'a Operation>> {
    let mut members = BTreeMap::<_, Vec<_>>::new();
    for operation in &facts.operations {
        if family.operations.contains(&operation.name)
            && family.paths.includes(&operation.path)
            && !family.adapters.includes(&operation.path)
        {
            members
                .entry(operation.name.as_str())
                .or_default()
                .push(operation);
        }
    }
    members
}

fn strategy_drift(
    base: &ProjectReport,
    current: &ProjectReport,
    settings: &Settings,
    paired: &BTreeMap<&str, &str>,
    covered: &impl Fn(&str) -> bool,
) -> Vec<Finding> {
    let policy = &settings.active.errors;
    let mut findings = Vec::new();
    for (index, family) in settings.families.iter().enumerate() {
        if !base.cohorts[index].complete || !current.cohorts[index].complete {
            continue;
        }
        let old = family_members(&base.history, family);
        let new = family_members(&current.history, family);
        let family_name = &policy.families[index].name;
        let comparable = |previous: &Operation, operation: &Operation| {
            previous.stable
                && operation.stable
                && previous.parameters.is_some()
                && previous.parameters == operation.parameters
                && same_file(&previous.site, &operation.site, paired)
        };
        let mut carriers = BTreeMap::<_, Vec<_>>::new();
        let mut migrations = BTreeMap::new();
        let mut base_known = 0;
        for (&name, definitions) in &old {
            let [peer] = definitions.as_slice() else {
                continue;
            };
            let Some(carrier) = peer.carrier.filter(|_| peer.stable) else {
                continue;
            };
            base_known += 1;
            carriers.entry(carrier).or_default().push(*peer);
            if let Some([now]) = new.get(name).map(Vec::as_slice) {
                if let Some(next) = now
                    .carrier
                    .filter(|&next| carrier != next && comparable(peer, now))
                {
                    *migrations.entry((carrier, next)).or_insert(0) += 1;
                }
            }
        }
        for (&name, members) in &new {
            let [operation] = members.as_slice() else {
                continue;
            };
            let Some(own) = operation
                .carrier
                .filter(|_| operation.stable && covered(&operation.site.path))
            else {
                continue;
            };
            let previous = match old.get(name).map(Vec::as_slice) {
                Some([previous])
                    if comparable(previous, operation)
                        && previous.carrier.is_some_and(|carrier| carrier != own) =>
                {
                    Some(*previous)
                }
                None => None,
                _ => continue,
            };
            let from = previous.and_then(|operation| operation.carrier);
            let peer_count = |carrier: Carrier| usize::from(from == Some(carrier));
            let peers = old.len() - usize::from(previous.is_some());
            let known = base_known - usize::from(previous.is_some());
            if known < policy.min_peer_functions
                || (known as f64 / peers as f64) < policy.min_known_ratio
            {
                continue;
            }
            let Some((&dominant, support)) = carriers.iter().find(|&(&carrier, peers)| {
                (peers.len() - peer_count(carrier)) as f64 / known as f64
                    >= policy.min_dominant_ratio
            }) else {
                continue;
            };
            if own == dominant || previous.is_some_and(|old| old.carrier != Some(dominant)) {
                continue;
            }
            let support_count = support.len() - peer_count(dominant);
            let migrated =
                migrations.get(&(dominant, own)).copied().unwrap_or(0) - peer_count(dominant);
            if migrated > support_count / 2 {
                continue;
            }
            let mut result = finding(policy::STRATEGY_DRIFT, &operation.site, family_name, vec![
                format!("Family {family_name}: {name} uses {}.", own.label()),
                format!("{support_count} of {known} known base peers use {}; {known} of {peers} base peers have a known carrier.", dominant.label()),
            ], Vec::new(), "medium");
            result
                .base_locations
                .extend(previous.map(|old| role(&old.site, "previous_contract")));
            result.base_locations.extend(
                support
                    .iter()
                    .filter(|peer| peer.name != name)
                    .take(5)
                    .map(|peer| role(&peer.site, "convention_peer")),
            );
            findings.push(result);
        }
    }
    findings
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::source::Coordinates;
    use std::cell::Cell;

    #[test]
    fn verifies_each_original_once_for_a_shared_body() {
        let facts = |names: &[&str]| Facts {
            helpers: names
                .iter()
                .map(|&name| Body {
                    site: Location {
                        path: format!("{name}.cpp"),
                        range: Coordinates::new(name).range(0..name.len()),
                        role: None,
                    },
                    bytes: b"shared body".to_vec(),
                    name: name.to_owned(),
                    stable: true,
                    recovered: false,
                })
                .collect(),
            helper_definitions: names.iter().map(|name| (*name).to_owned()).collect(),
            ..Facts::default()
        };
        let base = facts(&["second", "first"]);
        let current = facts(&["first", "second", "new1", "new2", "new3"]);
        let paired = BTreeMap::from([("first.cpp", "first.cpp"), ("second.cpp", "second.cpp")]);
        let coverage_checks = Cell::new(0);
        let findings = new_helpers(&base, &current, &paired, &|_| {
            coverage_checks.set(coverage_checks.get() + 1);
            true
        });
        assert_eq!(findings.len(), 3);
        assert_eq!(coverage_checks.get(), 5);
        assert!(findings
            .iter()
            .all(|finding| finding.base_locations[0].path == "first.cpp"));
    }
}
