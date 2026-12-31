use super::FileReport;
use crate::config::{digest, Settings};
use crate::diagnostic::{Location, Report, ReportError, Suppression};
use crate::project::{policy::NEW_CYCLE, ContextualFinding};
use crate::rules;
use crate::source::Coordinates;
use std::collections::{BTreeMap, BTreeSet};
use std::ops::Range;

const PREFIX: &str = "slopjeger-ignore-next-line";

pub(super) fn collect(
    bytes: Range<usize>,
    text: &str,
    coordinates: &Coordinates,
    report: &mut FileReport,
    accept: impl Fn(Option<&str>) -> bool,
) {
    match parse(bytes, text, coordinates, &report.path, accept) {
        Some(Ok(directive)) => report.suppressions.push(directive),
        Some(Err(error)) => report.errors.push(error),
        None => {}
    }
}

pub(super) fn may_be_directive(comment: &str) -> bool {
    comment.contains(PREFIX)
}

pub(super) fn parse(
    mut bytes: Range<usize>,
    text: &str,
    coordinates: &Coordinates,
    path: &str,
    accept: impl Fn(Option<&str>) -> bool,
) -> Option<Result<Suppression, ReportError>> {
    if text.as_bytes().get(bytes.end - 1..bytes.end + 1) == Some(b"\r\n") {
        bytes.end -= 1;
    }
    let comment = &text[bytes.clone()];
    let body = comment.strip_prefix("//").or_else(|| {
        comment
            .strip_prefix("/*")
            .and_then(|body| body.strip_suffix("*/"))
    })?;
    let directive = body.trim_start().strip_prefix(PREFIX)?;
    let range = coordinates.range(bytes);
    let prefix = &text[..range.start_byte];
    let line_prefix = prefix.rsplit('\n').next().unwrap_or("");
    let prior_line = prefix
        .strip_suffix(line_prefix)
        .and_then(|prefix| prefix.strip_suffix('\n'))
        .and_then(|prefix| prefix.rsplit('\n').next());
    let suffix = &text[range.end_byte..];
    let standalone = range.start.line == range.end.line
        && line_prefix.trim_start_matches('\u{feff}').trim().is_empty()
        && !prior_line.is_some_and(|line| line.trim_end().ends_with('\\'))
        && suffix
            .split('\n')
            .next()
            .is_some_and(|line| line.trim().is_empty())
        && !comment.trim_end().ends_with('\\');
    let parsed = directive
        .strip_prefix('[')
        .and_then(|value| value.split_once("]:"))
        .and_then(|(rule, reason)| rules::get(rule).map(|rule| (rule.id, reason.trim())));
    if !accept(parsed.map(|(id, _)| id)) {
        return None;
    }
    if let Some((rule_id, reason)) = parsed.filter(|(_, reason)| standalone && !reason.is_empty()) {
        Some(Ok(Suppression {
            rule_id,
            path: path.to_owned(),
            range,
            reason: reason.to_owned(),
            status: "stale",
            matches: Vec::new(),
        }))
    } else {
        Some(Err(ReportError {
            code: "invalid_suppression",
            message:
                "expected a standalone slopjeger-ignore-next-line[registered-rule]: reason comment"
                    .into(),
            location: Some(Location {
                path: path.to_owned(),
                range,
                role: None,
            }),
        }))
    }
}

pub(super) fn apply_architecture(
    records: &mut [FileReport],
    indices: &BTreeMap<String, usize>,
    comments: Vec<(String, Vec<Result<Suppression, ReportError>>)>,
    findings: Vec<ContextualFinding>,
    report: &mut Report,
) {
    if comments.is_empty() {
        for ContextualFinding {
            finding,
            dependency,
            contexts,
        } in findings
        {
            if report.waived.is_some() {
                report
                    .dependencies
                    .insert(finding.fingerprint.clone(), (dependency, contexts));
            }
            report.findings.push(finding);
        }
        return;
    }
    let mut directives = BTreeMap::new();
    let mut active = BTreeMap::new();
    let mut errors = BTreeMap::new();
    for (entry, comments) in comments {
        let record = &records[indices[&entry]];
        let unverified = !record.reasons.is_empty() || !record.issues.is_empty();
        for comment in comments {
            match comment {
                Ok(directive) if indices.contains_key(&directive.path) => {
                    let site = (directive.path.clone(), directive.range.start_byte);
                    if directive.rule_id == NEW_CYCLE {
                        report
                            .cycle_suppression_contexts
                            .entry(site.clone())
                            .or_default()
                            .insert(entry.clone());
                    } else {
                        active.insert(
                            (
                                entry.clone(),
                                directive.path.clone(),
                                directive.range.start.line + 1,
                            ),
                            site.clone(),
                        );
                    }
                    let audit = directives.entry(site).or_insert(directive);
                    if unverified {
                        audit.status = "unverified";
                    }
                }
                Err(error) => {
                    if let Some(site) = error
                        .location
                        .as_ref()
                        .filter(|site| indices.contains_key(&site.path))
                    {
                        errors.insert(site.clone(), error);
                    }
                }
                _ => {}
            }
        }
    }
    for ContextualFinding {
        finding,
        dependency,
        contexts,
    } in findings
    {
        let matched: Vec<_> = contexts
            .iter()
            .filter_map(|entry| {
                let key = (
                    entry.clone(),
                    finding.path.clone(),
                    finding.range.start.line,
                );
                active.get(&key).map(|site| (entry, site))
            })
            .collect();
        let fully_suppressed = matched.len() == contexts.len();
        if !matched.is_empty() {
            // Keep the original fingerprint for an entirely suppressed finding.
            // A partial waiver has a separate audit identity from the visible finding.
            let fingerprint = if fully_suppressed {
                finding.fingerprint.clone()
            } else {
                let entries: Vec<_> = matched.iter().map(|(entry, _)| entry).collect();
                digest(
                    &serde_json::to_vec(&(&finding.fingerprint, entries))
                        .expect("serializable suppression"),
                )
            };
            let sites: BTreeSet<_> = matched.into_iter().map(|(_, site)| site).collect();
            for site in &sites {
                directives.get_mut(*site).expect("active directive").status = "matched";
            }
            let first = sites.first().expect("matching directive");
            directives
                .get_mut(*first)
                .expect("active directive")
                .matches
                .push(fingerprint);
        }
        if report.waived.is_some() {
            report
                .dependencies
                .insert(finding.fingerprint.clone(), (dependency, contexts));
        }
        if !fully_suppressed {
            report.findings.push(finding);
        } else if let Some(waived) = &mut report.waived {
            waived.push(finding);
        }
    }
    for ((path, start), mut directive) in directives {
        let record = &mut records[indices[&path]];
        record
            .suppressions
            .retain(|other| other.rule_id != directive.rule_id || other.range.start_byte != start);
        directive.matches.sort_unstable();
        report.suppressions.push(directive);
    }
    for (site, error) in errors {
        let record = &mut records[indices[&site.path]];
        if !record
            .errors
            .iter()
            .any(|prior| prior.code == error.code && prior.location.as_ref() == Some(&site))
        {
            record.errors.push(error);
        }
    }
}

pub(super) fn apply(settings: &Settings, result: &mut FileReport, capture_waived: bool) {
    let directives = &mut result.suppressions;
    let mut by_line = BTreeMap::new();
    for (index, directive) in directives.iter_mut().enumerate() {
        if settings.active.rules.contains_key(directive.rule_id) {
            if !result.reasons.is_empty() || !result.issues.is_empty() {
                directive.status = "unverified";
            }
            by_line.insert((directive.rule_id, directive.range.start.line + 1), index);
        } else {
            directive.status = "disabled";
        }
    }
    for finding in result.findings.extract_if(.., |finding| {
        let Some(&index) = by_line.get(&(finding.rule_id, finding.range.start.line)) else {
            return false;
        };
        directives[index].status = "matched";
        directives[index].matches.push(finding.fingerprint.clone());
        true
    }) {
        if capture_waived {
            result.waived.push(finding);
        }
    }
    for directive in directives {
        directive.matches.sort_unstable();
    }
}
