use super::{finding, policy::CONVENTIONS, role, ProjectReport};
use crate::config::Settings;
use crate::diagnostic::{Finding, Location};
use crate::frontend::lookup::Signature;
use crate::models::Contract;
use serde::Serialize;
use std::collections::BTreeMap;
use std::path::PathBuf;

#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Carrier {
    Expected,
    Optional,
    Status,
}

impl Carrier {
    pub fn label(self) -> &'static str {
        match self {
            Self::Expected => "expected",
            Self::Optional => "optional",
            Self::Status => "status",
        }
    }
}

pub(super) fn carrier(signature: &Signature, settings: &Settings) -> Option<Carrier> {
    match settings.registry.classify_signature(signature)?.contract {
        Contract::Expected => Some(Carrier::Expected),
        Contract::Optional => Some(Carrier::Optional),
        Contract::Status { .. } => Some(Carrier::Status),
        Contract::Logging => None,
    }
}

#[derive(Debug)]
pub(super) struct Operation {
    pub name: String,
    pub path: PathBuf,
    pub carrier: Option<Carrier>,
    pub site: Location,
    pub parameters: Option<Vec<String>>,
    pub stable: bool,
}

#[derive(Debug, Serialize)]
pub struct Cohort {
    pub family: String,
    pub eligible: usize,
    pub known: usize,
    pub unknown: usize,
    pub carriers: BTreeMap<Carrier, usize>,
    pub complete: bool,
}

pub(super) fn analyze<'a>(
    operations: impl Iterator<Item = &'a Operation>,
    settings: &Settings,
    family_complete: &[bool],
    report: &mut ProjectReport,
    findings: &mut Vec<Finding>,
) {
    let mut groups = BTreeMap::<_, Vec<_>>::new();
    for operation in operations {
        groups.entry(&operation.name).or_default().push(operation);
    }
    let policy = &settings.active.errors;
    for ((family, paths), &complete) in policy
        .families
        .iter()
        .zip(&settings.families)
        .zip(family_complete)
    {
        let mut counts = BTreeMap::new();
        let mut members = Vec::new();
        let mut eligible = 0;
        for name in &paths.operations {
            let mut group = groups.get(name).into_iter().flatten().filter(|operation| {
                paths.paths.includes(&operation.path) && !paths.adapters.includes(&operation.path)
            });
            let Some(operation) = group.next() else {
                continue;
            };
            eligible += 1;
            if let Some(carrier) = operation.carrier.filter(|_| group.next().is_none()) {
                *counts.entry(carrier).or_insert(0) += 1;
                members.push((*operation, carrier));
            }
        }
        let known = members.len();
        if complete && eligible > 1 && settings.active.rules.contains_key(CONVENTIONS) {
            let peers = eligible - 1;
            let known_peers = known.saturating_sub(1);
            if known_peers >= policy.min_peer_functions
                && known_peers as f64 / peers as f64 >= policy.min_known_ratio
            {
                for &(operation, own) in &members {
                    let Some((&dominant, &support)) =
                        counts.iter().find(|&(&carrier, &support)| {
                            carrier != own
                                && support as f64 / known_peers as f64 >= policy.min_dominant_ratio
                        })
                    else {
                        continue;
                    };
                    findings.push(finding(CONVENTIONS, &operation.site, &family.name, vec![
                        format!("Family {}: {} uses {}.", family.name, operation.name, own.label()),
                        format!("{support} of {known_peers} known peers use {}; {known_peers} of {peers} peers have a known carrier.", dominant.label()),
                    ], members.iter().filter(|(_, carrier)| *carrier == dominant).take(5)
                        .map(|(peer, _)| role(&peer.site, "convention_peer")).collect(), "medium"));
                }
            }
        }
        report.cohorts.push(Cohort {
            family: family.name.clone(),
            eligible,
            known,
            unknown: eligible - known,
            carriers: counts,
            complete,
        });
    }
}
