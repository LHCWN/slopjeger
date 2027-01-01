//! Stable finding identities and review reports from full snapshot scans.
mod baseline;
mod review;
mod sources;

pub use baseline::{check_baseline, write_baseline};

use crate::config::Settings;
use crate::diagnostic::{Coverage, Finding, Location, Relation, Report, ReportError};
use crate::engine::{git_options, open_git, scan_inner, ScanOptions};
use crate::project::{policy, Dependency};
use crate::rules::{self, ASSERTION_REGRESSION, NEW_SUPPRESSION};
use crate::source::{AnalysisInputs, ExternalHeaders, Snapshot, SourceRange};
use serde::Serialize;
use sources::{fingerprint, Moves, Recording, Sources};
use std::collections::{BTreeMap, BTreeSet};
use std::ffi::OsStr;
use std::ops::Range;
use std::path::{Path, PathBuf};

const IDENTITY_VERSION: &str = "2";

#[derive(Debug, Default, Serialize)]
pub struct Audit {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub base_revision: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub base_coverage: Option<Coverage>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub base_errors: Vec<ReportError>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub changed_policy: Vec<&'static str>,
    pub counts: Counts,
    pub groups: Vec<Group>,
}

#[derive(Debug, Default, Serialize)]
pub struct Counts {
    pub introduced: usize,
    pub unchanged: usize,
    pub resolved: usize,
    pub uncertain: usize,
    pub suppressed: usize,
    pub baselined: usize,
    pub stale: usize,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum State {
    Introduced,
    Unchanged,
    Resolved,
    Uncertain,
    Baselined,
    Stale,
}

#[derive(Debug, Serialize)]
pub struct Group {
    pub state: State,
    pub path: String,
    pub rule_id: &'static str,
    pub identity: Option<String>,
    pub previous_count: usize,
    pub excess_current: usize,
    pub previous: Vec<Site>,
    pub current: Vec<Site>,
}

#[derive(Debug, Serialize)]
pub struct Site {
    pub path: String,
    pub range: SourceRange,
    pub fingerprint: String,
    pub suppressed: bool,
}

struct Observation {
    finding: Finding,
    key: Key,
    dependency: Option<Dependency>,
    contexts: BTreeSet<String>,
    suppressed: bool,
}

#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
struct Key {
    path: String,
    rule_id: &'static str,
    identity: Option<String>,
}

impl Observation {
    fn evidence_paths(&self) -> impl Iterator<Item = &str> {
        self.finding
            .related_locations
            .iter()
            .map(|site| site.path.as_str())
            .chain(
                self.dependency
                    .iter()
                    .map(|dependency| dependency.target.as_str()),
            )
            .chain(self.contexts.iter().map(String::as_str))
    }

    fn site(&self) -> Site {
        Site {
            path: self.finding.path.clone(),
            range: self.finding.range.clone(),
            fingerprint: self.finding.fingerprint.clone(),
            suppressed: self.suppressed,
        }
    }
}

impl Audit {
    fn record(
        &mut self,
        key: &Key,
        state: State,
        previous_count: usize,
        previous: &[Observation],
        current: Vec<Observation>,
        visible: &mut Vec<Finding>,
    ) {
        let present = current.iter().filter(|site| !site.suppressed).count();
        match state {
            State::Introduced => self.counts.introduced += present,
            State::Unchanged => self.counts.unchanged += present,
            State::Resolved => self.counts.resolved += previous_count,
            State::Uncertain => self.counts.uncertain += present.max(previous_count),
            State::Baselined => self.counts.baselined += present,
            State::Stale => self.counts.stale += previous_count,
        }
        self.groups.push(Group {
            state,
            path: key.path.clone(),
            rule_id: key.rule_id,
            identity: key.identity.clone(),
            previous_count,
            excess_current: current.len().saturating_sub(previous_count),
            previous: previous.iter().map(Observation::site).collect(),
            current: current.iter().map(Observation::site).collect(),
        });
        if matches!(state, State::Introduced | State::Uncertain) {
            visible.extend(
                current
                    .into_iter()
                    .filter(|site| !site.suppressed)
                    .map(|site| {
                        let mut finding = site.finding;
                        if state == State::Uncertain {
                            finding.blocking = false;
                        }
                        finding
                    }),
            );
        }
    }
}

fn scan_recorded(
    snapshot: &dyn Snapshot,
    headers: &ExternalHeaders<'_>,
    settings: &Settings,
    options: ScanOptions,
) -> (Report, Sources) {
    let snapshot = AnalysisInputs {
        source: snapshot,
        headers,
        entry_paths: settings.entry_paths.as_ref(),
    };
    let recording = Recording::new(&snapshot);
    let report = scan_inner(&recording, settings, options, true);
    (report, recording.finish())
}

fn span_tokens<'a>(
    sources: &'a Sources,
    path: &str,
    range: &SourceRange,
) -> Option<(String, Vec<&'a [u8]>)> {
    let source = sources.files.get(path)?;
    let range = range.start_byte..range.end_byte;
    let tokens = source.tokens(range.clone());
    (!tokens.is_empty()).then(|| (source.anchor(range), tokens))
}

fn observations(
    report: &mut Report,
    sources: &Sources,
    paired_paths: &BTreeMap<&str, &str>,
    base_sources: Option<&Sources>,
) -> Vec<Observation> {
    let visible = std::mem::take(&mut report.findings);
    let waived = report.waived.take().unwrap_or_default();
    let mut dependencies = std::mem::take(&mut report.dependencies);
    let mut result: Vec<_> = visible
        .into_iter()
        .map(|finding| (finding, false))
        .chain(waived.into_iter().map(|finding| (finding, true)))
        .map(|(finding, suppressed)| {
            let canonical = |path: &str| paired_paths.get(path).copied().unwrap_or(path).to_owned();
            let (dependency, contexts) = dependencies.remove(&finding.fingerprint).map_or_else(
                || (None, BTreeSet::new()),
                |(dependency, contexts)| (Some(dependency), contexts),
            );
            let identity = (|| {
                let (anchor, tokens) = span_tokens(sources, &finding.path, &finding.range)?;
                let mut related: Vec<_> = finding
                    .related_locations
                    .iter()
                    .map(|site| {
                        let (anchor, tokens) = span_tokens(sources, &site.path, &site.range)?;
                        Some(fingerprint([
                            if site.path == finding.path {
                                String::new()
                            } else {
                                canonical(&site.path)
                            },
                            site.role.unwrap_or("").to_owned(),
                            anchor,
                            fingerprint(tokens),
                        ]))
                    })
                    .collect::<Option<_>>()?;
                for site in &finding.base_locations {
                    let (anchor, tokens) = span_tokens(base_sources?, &site.path, &site.range)?;
                    related.push(fingerprint([
                        "base".to_owned(),
                        site.path.clone(),
                        site.role.unwrap_or("").to_owned(),
                        anchor,
                        fingerprint(tokens),
                    ]));
                }
                related.sort_unstable();
                let target = dependency.as_ref().map_or_else(String::new, |dependency| {
                    fingerprint([
                        dependency.relation.label(),
                        &canonical(&dependency.target),
                        &dependency.from_component,
                        &dependency.to_component,
                    ])
                });
                Some(fingerprint([
                    IDENTITY_VERSION.to_owned(),
                    finding.rule_id.to_owned(),
                    finding.rule_version.to_string(),
                    anchor,
                    fingerprint(tokens),
                    fingerprint(related),
                    target,
                ]))
            })();
            Observation {
                key: Key {
                    path: canonical(&finding.path),
                    rule_id: finding.rule_id,
                    identity,
                },
                finding,
                dependency,
                contexts,
                suppressed,
            }
        })
        .collect();
    result.sort_unstable_by(|a, b| {
        (
            &a.finding.path,
            &a.finding.range,
            a.finding.rule_id,
            &a.finding.fingerprint,
        )
            .cmp(&(
                &b.finding.path,
                &b.finding.range,
                b.finding.rule_id,
                &b.finding.fingerprint,
            ))
    });
    result
}

fn group<T>(items: impl IntoIterator<Item = (Key, T)>) -> BTreeMap<Key, Vec<T>> {
    let mut groups: BTreeMap<_, Vec<_>> = BTreeMap::new();
    for (key, item) in items {
        groups.entry(key).or_default().push(item);
    }
    groups
}

fn locations(finding: &Finding) -> impl Iterator<Item = (&str, &SourceRange)> {
    std::iter::once((finding.path.as_str(), &finding.range)).chain(
        finding
            .related_locations
            .iter()
            .map(|Location { path, range, .. }| (path.as_str(), range)),
    )
}

fn coverage_gap(report: &Report, path: &str, rule_id: &str) -> bool {
    report.coverage.issues.iter().any(|issue| {
        let syntax_only = issue.reason == "conditional_source"
            && crate::rules::get(rule_id).is_some_and(|rule| rule.local.is_some());
        !syntax_only
            && (issue.path == "."
                || issue.path == path
                || path
                    .strip_prefix(&issue.path)
                    .is_some_and(|rest| rest.starts_with('/')))
    }) || report
        .errors
        .iter()
        .any(|error| matches!(error.code, "inventory_failed" | "invalid_request"))
}

fn peer_coverage_gap(report: &Report, settings: &Settings, primary: &str, rule_id: &str) -> bool {
    match rule_id {
        policy::CLONES => report.coverage.issues.iter().any(|issue| {
            issue.path == "."
                || issue.path.contains('%')
                || !settings.gtest_paths.includes(Path::new(&issue.path))
        }),
        policy::CONVENTIONS => report.project.as_ref().is_some_and(|project| {
            project
                .cohorts
                .iter()
                .zip(&settings.families)
                .any(|(cohort, family)| {
                    !cohort.complete
                        && (primary.contains('%')
                            || family.paths.includes(Path::new(primary))
                                && !family.adapters.includes(Path::new(primary)))
                })
        }),
        _ => false,
    }
}

fn uncertain(
    site: &Observation,
    other: &Report,
    settings: &Settings,
    paired: &BTreeMap<&str, &str>,
    ambiguous: &BTreeSet<&str>,
) -> bool {
    let finding = &site.finding;
    if finding.confidence == "low" {
        return true;
    }
    let primary = paired
        .get(finding.path.as_str())
        .copied()
        .unwrap_or(&finding.path);
    peer_coverage_gap(other, settings, primary, finding.rule_id)
        || std::iter::once(finding.path.as_str())
            .chain(site.evidence_paths())
            .any(|path| {
                ambiguous.contains(path)
                    || coverage_gap(
                        other,
                        paired.get(path).copied().unwrap_or(path),
                        finding.rule_id,
                    )
            })
}

type DependencyTargets<'a> = BTreeMap<(&'a str, Relation, String), BTreeSet<&'a str>>;

fn dependency_site(sources: &Sources, path: &str, range: &SourceRange) -> Option<String> {
    let (anchor, tokens) = span_tokens(sources, path, range)?;
    Some(fingerprint([anchor, fingerprint(tokens)]))
}

fn dependency_targets<'a>(report: &'a Report, sources: &Sources) -> DependencyTargets<'a> {
    let mut targets = DependencyTargets::new();
    for edge in report.project.iter().flat_map(|project| &project.edges) {
        let site = &edge.observed.site;
        let target = edge
            .definition
            .as_ref()
            .map(|site| site.path.as_str())
            .or(edge.observed.target_path.as_deref());
        if let (Some(target), Some(identity)) =
            (target, dependency_site(sources, &site.path, &site.range))
        {
            targets
                .entry((&site.path, edge.observed.kind, identity))
                .or_default()
                .insert(target);
        }
    }
    targets
}

fn changed_evidence(
    site: &Observation,
    base: &Sources,
    current: &Sources,
    paired: &BTreeMap<&str, &str>,
    partial_selection: bool,
) -> bool {
    let finding = &site.finding;
    locations(finding).any(|(path, range)| {
        let old_path = paired.get(path).copied().unwrap_or(path);
        match base.files.get(old_path) {
            Some(source) => span_tokens(current, path, range)
                .is_some_and(|(anchor, tokens)| !source.contains(&tokens, &anchor)),
            None => !base.known.contains(old_path) && (!partial_selection || path == finding.path),
        }
    })
}

fn prior_unique_site(
    site: &Observation,
    base: &Sources,
    current: &Sources,
) -> Option<Range<usize>> {
    let finding = &site.finding;
    if finding.related_locations.is_empty() || !base.selected.contains(&site.key.path) {
        return None;
    }
    let old = base.files.get(&site.key.path)?;
    let new = current.files.get(&finding.path)?;
    let range = finding.range.start_byte..finding.range.end_byte;
    let tokens = new.tokens(range.clone());
    let anchor = new.anchor(range.clone());
    let prior = old.unique_match(&tokens, &anchor)?;
    (new.unique_match(&tokens, &anchor) == Some(range)).then_some(prior)
}

pub fn compare_git(
    root: &Path,
    revision: &OsStr,
    paths: &[PathBuf],
    settings: &Settings,
    workers: usize,
) -> Report {
    let snapshots = match open_git(root, revision, paths) {
        Ok(snapshots) => snapshots,
        Err(report) => {
            let mut report = *report;
            report.mode = "diff";
            return report;
        }
    };
    let headers = ExternalHeaders::shared(&settings.external_include_paths);
    let (mut base, old) = scan_recorded(
        snapshots.base(),
        &headers,
        settings,
        git_options(&snapshots, workers),
    );
    let (mut report, new) = scan_recorded(
        snapshots.worktree(),
        &headers,
        settings,
        git_options(&snapshots, workers),
    );
    base.coverage.stages.git = 1;
    report.coverage.stages.git = 1;
    report.mode = "diff";
    let moves = Moves::between(
        &old,
        &new,
        |path| !coverage_gap(&base, path, ""),
        |path| !coverage_gap(&report, path, ""),
    );
    if settings
        .active
        .rules
        .keys()
        .any(|id| policy::is_history_rule(id))
    {
        let history = crate::project::history::compare(
            &base,
            &report,
            settings,
            &moves.old_for_new,
            |path| !moves.ambiguous_new.contains(path),
            |path| new.selected.contains(path),
        );
        add_history_findings(&mut report, history);
    }
    if settings.active.rules.contains_key(ASSERTION_REGRESSION) {
        let findings = review::assertion_regressions(&old, &new, settings, &moves, &base, &report);
        add_history_findings(
            &mut report,
            findings
                .into_iter()
                .map(|finding| (finding, BTreeSet::new()))
                .collect(),
        );
    }
    let mut sides: BTreeMap<Key, (Vec<Observation>, Vec<Observation>)> = BTreeMap::new();
    let mut unidentified = BTreeMap::<_, BTreeSet<_>>::new();
    for site in observations(&mut base, &old, &BTreeMap::new(), None) {
        if site.key.identity.is_none() {
            unidentified
                .entry(site.key.path.clone())
                .or_default()
                .insert((
                    site.key.rule_id,
                    site.finding.range.start_byte,
                    site.finding.range.end_byte,
                ));
        }
        sides.entry(site.key.clone()).or_default().0.push(site);
    }
    for site in observations(&mut report, &new, &moves.old_for_new, Some(&old)) {
        sides.entry(site.key.clone()).or_default().1.push(site);
    }
    let targets = std::cell::OnceCell::new();
    let mut audit = Audit {
        base_revision: Some(snapshots.base().revision().to_owned()),
        ..Audit::default()
    };
    let mut visible = Vec::new();
    for (key, (previous, current)) in sides {
        if key.identity.is_none() || !previous.is_empty() && !current.is_empty() {
            // An inserted copy can inherit the original's surrounding statements.
            let state = if key.identity.is_some() && previous.len() == current.len() {
                State::Unchanged
            } else {
                State::Uncertain
            };
            audit.record(
                &key,
                state,
                previous.len(),
                &previous,
                current,
                &mut visible,
            );
            continue;
        }
        for site in previous {
            let state = if uncertain(
                &site,
                &report,
                settings,
                &moves.new_for_old,
                &moves.ambiguous_old,
            ) {
                State::Uncertain
            } else {
                State::Resolved
            };
            audit.record(&key, state, 1, &[site], Vec::new(), &mut visible);
        }
        for site in current {
            let state = if rules::requires_diff(site.finding.rule_id)
                || !uncertain(
                    &site,
                    &base,
                    settings,
                    &moves.old_for_new,
                    &moves.ambiguous_new,
                ) && (changed_evidence(
                    &site,
                    &old,
                    &new,
                    &moves.old_for_new,
                    base.coverage.scope == "selection",
                ) || site.dependency.as_ref().is_some_and(|dependency| {
                    let targets = targets.get_or_init(|| dependency_targets(&base, &old));
                    dependency_site(&new, &site.finding.path, &site.finding.range)
                        .and_then(|id| {
                            targets.get(&(site.key.path.as_str(), dependency.relation, id))
                        })
                        .is_some_and(|old| !old.contains(dependency.target.as_str()))
                }) || prior_unique_site(&site, &old, &new).is_some_and(|prior| {
                    // Full identities already failed to match. At a unique, covered
                    // site, the new association can use witnesses that existed at base.
                    !unidentified.get(&site.key.path).is_some_and(|sites| {
                        sites.contains(&(site.key.rule_id, prior.start, prior.end))
                    }) && !uncertain(&site, &report, settings, &BTreeMap::new(), &BTreeSet::new())
                })) {
                State::Introduced
            } else {
                State::Uncertain
            };
            audit.record(&key, state, 0, &[], vec![site], &mut visible);
        }
    }

    if base.summary.exit_code == 2 {
        add_error(
            &mut report,
            "base_scan_failed",
            "the base scan could not complete".into(),
        );
    }
    for name in [".slopjeger.toml", ".slopjegerignore"] {
        let limit = crate::config::POLICY_FILE_BYTES;
        match snapshots
            .base()
            .read_policy(name, limit)
            .and_then(|before| {
                snapshots
                    .worktree()
                    .read_policy(name, limit)
                    .map(|after| before != after)
            }) {
            Ok(true) => audit.changed_policy.push(name),
            Ok(false) => {}
            Err(error) => add_error(
                &mut report,
                "policy_audit_failed",
                format!("{name}: {error}"),
            ),
        }
    }
    if settings.active.rules.contains_key(NEW_SUPPRESSION) {
        review::suppression_changes(
            &base,
            &mut report,
            &old,
            &new,
            &moves,
            &mut audit,
            &mut visible,
        );
    }
    audit.base_coverage = Some(base.coverage);
    audit.base_errors = base.errors;
    let drift: BTreeSet<_> = visible
        .iter()
        .filter(|finding| finding.rule_id == policy::STRATEGY_DRIFT)
        .map(|finding| {
            (
                finding.path.clone(),
                finding.range.clone(),
                finding.evidence[0].clone(),
            )
        })
        .collect();
    if !drift.is_empty() {
        visible.retain(|finding| {
            finding.rule_id != policy::CONVENTIONS
                || !drift.contains(&(
                    finding.path.clone(),
                    finding.range.clone(),
                    finding.evidence[0].clone(),
                ))
        });
    }
    let regressions: BTreeSet<_> = visible
        .iter()
        .filter(|finding| finding.rule_id == ASSERTION_REGRESSION)
        .map(|finding| (finding.path.clone(), finding.range.clone()))
        .collect();
    if !regressions.is_empty() {
        visible.retain(|finding| {
            finding.rule_id != "tests.trivial-assertion"
                || !regressions.contains(&(finding.path.clone(), finding.range.clone()))
        });
    }
    finish(report, audit, visible)
}

fn add_history_findings(report: &mut Report, findings: Vec<(Finding, BTreeSet<String>)>) {
    if findings.is_empty() {
        return;
    }
    let mut directives = BTreeMap::new();
    for directive in &mut report.suppressions {
        if rules::requires_diff(directive.rule_id) {
            directives.insert(
                (
                    directive.rule_id,
                    directive.path.clone(),
                    directive.range.start.line + 1,
                ),
                directive,
            );
        }
    }
    for (finding, contexts) in findings {
        let key = (
            finding.rule_id,
            finding.path.clone(),
            finding.range.start.line,
        );
        if let Some(directive) = directives.get_mut(&key) {
            let site = (directive.path.clone(), directive.range.start_byte);
            let active = report.cycle_suppression_contexts.get(&site);
            if contexts
                .iter()
                .all(|entry| active.is_some_and(|active| active.contains(entry)))
            {
                directive.status = "matched";
                directive.matches.push(finding.fingerprint.clone());
                report.waived.get_or_insert_with(Vec::new).push(finding);
                continue;
            }
        }
        report.findings.push(finding);
    }
    for directive in directives.values_mut() {
        directive.matches.sort_unstable();
    }
}

fn add_error(report: &mut Report, code: &'static str, message: String) {
    report.errors.push(ReportError {
        code,
        message,
        location: None,
    });
}

fn finish(mut report: Report, mut audit: Audit, mut visible: Vec<Finding>) -> Report {
    visible.sort_unstable_by(|a, b| {
        (&a.path, &a.range, a.rule_id, &a.fingerprint).cmp(&(
            &b.path,
            &b.range,
            b.rule_id,
            &b.fingerprint,
        ))
    });
    report.findings = visible;
    report.finish();
    audit.counts.suppressed = report.summary.suppressed_findings;
    report.comparison = Some(audit);
    report
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::diagnostic::Suppression;
    use crate::source::Coordinates;

    #[test]
    fn partial_cycle_waivers_do_not_count_as_suppressed_findings() {
        let coordinates = Coordinates::new("// waiver\n#include \"a.hpp\"\n");
        let directive = Suppression {
            rule_id: policy::NEW_CYCLE,
            path: "b.hpp".into(),
            range: coordinates.range(0..9),
            reason: "intentional context".into(),
            status: "stale",
            matches: Vec::new(),
        };
        let primary = Location {
            path: directive.path.clone(),
            range: coordinates.range(19..26),
            role: None,
        };
        let finding = crate::project::finding(
            policy::NEW_CYCLE,
            &primary,
            "cycle",
            Vec::new(),
            Vec::new(),
            "high",
        );
        let fingerprint = finding.fingerprint.clone();
        let mut report = Report::default();
        report.suppressions.push(directive);
        report
            .cycle_suppression_contexts
            .insert(("b.hpp".into(), 0), BTreeSet::from(["first.cpp".into()]));
        add_history_findings(
            &mut report,
            vec![(
                finding,
                BTreeSet::from(["first.cpp".into(), "second.cpp".into()]),
            )],
        );
        report.finish();
        assert_eq!(report.findings[0].fingerprint, fingerprint);
        assert_eq!(report.suppressions[0].status, "stale");
        assert!(report.suppressions[0].matches.is_empty());
        assert_eq!(report.summary.suppressed_findings, 0);
    }
}
