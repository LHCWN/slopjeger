use super::FileReport;
use crate::config::Settings;
use crate::diagnostic::{Location, ReportError, Suppression};
use crate::rules;
use crate::source::Coordinates;
use std::collections::BTreeMap;

const PREFIX: &str = "slopjeger-ignore-next-line";

pub(super) fn collect(
    mut bytes: std::ops::Range<usize>,
    text: &str,
    coordinates: &Coordinates,
    report: &mut FileReport,
    accept: impl Fn(Option<&str>) -> bool,
) {
    if text.as_bytes().get(bytes.end - 1..bytes.end + 1) == Some(b"\r\n") {
        bytes.end -= 1;
    }
    let comment = &text[bytes.clone()];
    let Some(body) = comment.strip_prefix("//").or_else(|| {
        comment
            .strip_prefix("/*")
            .and_then(|body| body.strip_suffix("*/"))
    }) else {
        return;
    };
    let Some(directive) = body.trim_start().strip_prefix(PREFIX) else {
        return;
    };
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
        return;
    }
    if let Some((rule_id, reason)) = parsed.filter(|(_, reason)| standalone && !reason.is_empty()) {
        report.suppressions.push(Suppression {
            rule_id,
            path: report.path.clone(),
            range,
            reason: reason.to_owned(),
            status: "stale",
            matches: Vec::new(),
        });
    } else {
        report.errors.push(ReportError {
            code: "invalid_suppression",
            message:
                "expected a standalone slopjeger-ignore-next-line[registered-rule]: reason comment"
                    .into(),
            location: Some(Location {
                path: report.path.clone(),
                range,
                role: None,
            }),
        });
    }
}

pub(super) fn apply(settings: &Settings, result: &mut FileReport) {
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
    result.findings.retain(|finding| {
        let Some(&index) = by_line.get(&(finding.rule_id, finding.range.start.line)) else {
            return true;
        };
        directives[index].status = "matched";
        directives[index].matches.push(finding.fingerprint.clone());
        false
    });
    for directive in directives {
        directive.matches.sort_unstable();
    }
}
