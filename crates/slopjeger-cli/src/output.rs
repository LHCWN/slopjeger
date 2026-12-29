use crate::Format;
use slopjeger_core::diagnostic::Report;
use std::io::{self, Write};

pub(super) fn report(report: &Report, format: Format) -> io::Result<u8> {
    let mut stdout = io::BufWriter::new(io::stdout().lock());
    let written = match format {
        Format::Json => serde_json::to_writer_pretty(&mut stdout, report)
            .map_err(io::Error::from)
            .and_then(|()| writeln!(stdout)),
        Format::Text => text(report, &mut stdout, &mut io::stderr().lock()),
    }
    .and_then(|()| stdout.flush());
    match written {
        Err(error) if error.kind() != io::ErrorKind::BrokenPipe => Err(error),
        _ => Ok(report.summary.exit_code),
    }
}

fn text(report: &Report, out: &mut impl Write, errors: &mut impl Write) -> io::Result<()> {
    for finding in &report.findings {
        let start = &finding.range.start;
        writeln!(
            out,
            "{}:{}:{}: {} [{}]",
            finding.path, start.line, start.column, finding.message, finding.rule_id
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
        if finding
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
    for issue in &report.coverage.issues {
        if let Some(location) = &issue.location {
            let start = &location.range.start;
            writeln!(
                out,
                "{}:{}:{}: coverage {}",
                location.path, start.line, start.column, issue.reason
            )?;
        } else {
            writeln!(out, "{}: coverage {}", issue.path, issue.reason)?;
        }
    }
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
