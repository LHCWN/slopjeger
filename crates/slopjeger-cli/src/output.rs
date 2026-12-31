use crate::Format;
use slopjeger_core::comparison::State;
use slopjeger_core::diagnostic::{Coverage, Report};
use std::collections::BTreeSet;
use std::io::{self, Write};
use std::path::Path;

pub(super) fn report(report: &Report, format: Format, root: Option<&Path>) -> io::Result<u8> {
    let mut stdout = io::BufWriter::new(io::stdout().lock());
    let written = match format {
        Format::Json => serde_json::to_writer_pretty(&mut stdout, report)
            .map_err(io::Error::from)
            .and_then(|()| writeln!(stdout)),
        Format::Sarif => {
            serde_json::to_writer_pretty(&mut stdout, &crate::sarif::log(report, root))
                .map_err(io::Error::from)
                .and_then(|()| writeln!(stdout))
        }
        Format::Text => text(report, &mut stdout, &mut io::stderr().lock()),
    }
    .and_then(|()| stdout.flush());
    match written {
        Err(error) if error.kind() != io::ErrorKind::BrokenPipe => Err(error),
        _ => Ok(report.summary.exit_code),
    }
}

fn text(report: &Report, out: &mut impl Write, errors: &mut impl Write) -> io::Result<()> {
    let uncertain: BTreeSet<_> = report
        .comparison
        .iter()
        .flat_map(|audit| &audit.groups)
        .filter(|group| group.state == State::Uncertain)
        .flat_map(|group| group.current.iter().map(|site| site.fingerprint.as_str()))
        .collect();
    for finding in &report.findings {
        let start = &finding.range.start;
        writeln!(
            out,
            "{}:{}:{}: {} [{}]{}",
            finding.path,
            start.line,
            start.column,
            finding.message,
            finding.rule_id,
            if uncertain.contains(finding.fingerprint.as_str()) {
                " (comparison uncertain)"
            } else {
                ""
            }
        )?;
        for location in &finding.related_locations {
            let start = &location.range.start;
            writeln!(
                out,
                "  {} {}:{}:{}",
                location.role.unwrap_or("related").replace('_', " "),
                location.path,
                start.line,
                start.column,
            )?;
        }
        for location in &finding.base_locations {
            let start = &location.range.start;
            let revision = report
                .comparison
                .as_ref()
                .and_then(|audit| audit.base_revision.as_deref())
                .unwrap_or_default();
            writeln!(
                out,
                "  base {} {revision}:{}:{}:{}",
                location.role.unwrap_or("related").replace('_', " "),
                location.path,
                start.line,
                start.column
            )?;
        }
        if !finding.base_locations.is_empty()
            || finding
                .related_locations
                .iter()
                .any(|location| location.role.is_some())
        {
            for evidence in &finding.evidence {
                writeln!(out, "  {evidence}")?;
            }
        }
        writeln!(out, "  {}", finding.suggestion)?;
    }
    if let Some(project) = &report.project {
        for cycle in &project.cycles {
            writeln!(out, "Component cycle {}", cycle.components.join(" -> "))?;
            if let Some(context) = &cycle.context {
                writeln!(out, "  Observed together in {context}")?;
            }
            for &edge in &cycle.edges {
                let site = &project.edges[edge].observed.site;
                writeln!(
                    out,
                    "  {}:{}:{}",
                    site.path, site.range.start.line, site.range.start.column
                )?;
            }
        }
        for cohort in &project.cohorts {
            writeln!(
                out,
                "Family {}: {} known of {} eligible operations{}",
                cohort.family,
                cohort.known,
                cohort.eligible,
                if cohort.complete {
                    ""
                } else {
                    " (incomplete scope)"
                }
            )?;
            for (carrier, count) in &cohort.carriers {
                writeln!(out, "  {} {count}", carrier.label())?;
            }
        }
    }
    for suppression in &report.suppressions {
        writeln!(
            out,
            "{}:{}: suppression {} [{}] — {}",
            suppression.path,
            suppression.range.start.line,
            suppression.status,
            suppression.rule_id,
            suppression.reason
        )?;
    }
    if let Some(audit) = &report.comparison {
        let counts = &audit.counts;
        writeln!(
            out,
            "{} introduced, {} unchanged, {} resolved, {} uncertain, {} suppressed, {} baselined, {} stale",
            counts.introduced, counts.unchanged, counts.resolved, counts.uncertain,
            counts.suppressed, counts.baselined, counts.stale
        )?;
        for path in &audit.changed_policy {
            writeln!(out, "{path} changed since the base revision")?;
        }
        for group in &audit.groups {
            if group.state == State::Uncertain
                && group.previous_count > 0
                && group.excess_current > 0
            {
                writeln!(
                    out,
                    "{}: {} excess occurrence(s) across {} candidate sites [{}]",
                    group.path,
                    group.excess_current,
                    group.current.len(),
                    group.rule_id
                )?;
            }
        }
        for error in &audit.base_errors {
            writeln!(errors, "base: {} [{}]", error.message, error.code)?;
        }
        if let Some(coverage) = &audit.base_coverage {
            coverage_issues(coverage, "base: ", out)?;
        }
    }
    coverage_issues(&report.coverage, "", out)?;
    if report.active_config.is_some() {
        let coverage = &report.coverage;
        if coverage.empty_scope {
            writeln!(out, "No eligible source files.")?;
        }
        writeln!(
            out,
            "{} finding(s), {} suppressed, {} analyzed, {} partial, {} skipped, {} excluded",
            report.summary.findings,
            report.summary.suppressed_findings,
            coverage.analyzed_files,
            coverage.partial_files,
            coverage.skipped_files,
            coverage.excluded_files_or_directories
        )?;
    }
    for error in &report.errors {
        if let Some(location) = &error.location {
            write!(
                errors,
                "{}:{}:{}: ",
                location.path, location.range.start.line, location.range.start.column
            )?;
        }
        writeln!(errors, "{} [{}]", error.message, error.code)?;
    }
    Ok(())
}

fn coverage_issues(coverage: &Coverage, prefix: &str, out: &mut impl Write) -> io::Result<()> {
    for issue in &coverage.issues {
        if let Some(location) = &issue.location {
            let start = &location.range.start;
            writeln!(
                out,
                "{prefix}{}:{}:{}: coverage {}",
                location.path, start.line, start.column, issue.reason
            )?;
        } else {
            writeln!(out, "{prefix}{}: coverage {}", issue.path, issue.reason)?;
        }
    }
    Ok(())
}
