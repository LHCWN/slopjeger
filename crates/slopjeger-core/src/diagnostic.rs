use crate::config::{ActiveConfig, Severity};
pub use crate::project::{
    Carrier, Cohort, Cycle, Declaration, Edge, ObservedEdge, ProjectReport, Relation,
};
use crate::source::{Excluded, SourceRange};
use serde::Serialize;
use std::collections::{BTreeMap, BTreeSet};

#[derive(Debug, Serialize)]
pub struct Report {
    pub schema_version: u32,
    pub tool_version: &'static str,
    pub mode: &'static str,
    pub config_digest: Option<String>,
    pub active_config: Option<ActiveConfig>,
    pub coverage: Coverage,
    pub findings: Vec<Finding>,
    pub suppressions: Vec<Suppression>,
    pub errors: Vec<ReportError>,
    pub summary: Summary,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub project: Option<ProjectReport>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub comparison: Option<crate::comparison::Audit>,
    #[serde(skip)]
    pub(crate) waived: Option<Vec<Finding>>,
    #[serde(skip)]
    pub(crate) dependencies: BTreeMap<
        String,
        (
            crate::project::Dependency,
            std::collections::BTreeSet<String>,
        ),
    >,
    #[serde(skip)]
    pub(crate) cycle_suppression_contexts: BTreeMap<(String, usize), BTreeSet<String>>,
}

#[derive(Debug, Default, Serialize)]
pub struct Coverage {
    pub complete: bool,
    pub scope: &'static str,
    pub empty_scope: bool,
    pub eligible_files: usize,
    pub analyzed_files: usize,
    pub partial_files: usize,
    pub skipped_files: usize,
    pub eligible_bytes: u64,
    pub analyzed_bytes: u64,
    pub partial_bytes: u64,
    pub skipped_bytes: u64,
    pub excluded_files_or_directories: usize,
    pub excluded: Vec<Excluded>,
    pub issues: Vec<CoverageIssue>,
    pub stages: StageCounts,
}

#[derive(Debug, Default, Serialize)]
pub struct StageCounts {
    pub raw_parse: usize,
    pub preprocessing: usize,
    pub project_index: usize,
    #[serde(skip_serializing_if = "is_zero")]
    pub recovered_index: usize,
    pub git: usize,
}

fn is_zero(count: &usize) -> bool {
    *count == 0
}

#[derive(Debug, Serialize)]
pub struct CoverageIssue {
    pub path: String,
    pub reason: &'static str,
    pub bytes: u64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub location: Option<Location>,
    /// Policy membership computed from the native or raw Git path.
    #[serde(skip)]
    pub(crate) test_path: bool,
}

#[derive(Debug, Serialize)]
pub struct Finding {
    pub rule_id: &'static str,
    pub rule_version: u32,
    pub severity: Severity,
    pub confidence: &'static str,
    pub blocking: bool,
    pub path: String,
    pub range: SourceRange,
    pub message: &'static str,
    pub evidence: Vec<String>,
    pub related_locations: Vec<Location>,
    /// Evidence in the commit identified by the comparison's base revision.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub base_locations: Vec<Location>,
    pub suggestion: &'static str,
    pub legitimate_if: &'static str,
    pub fingerprint: String,
}

#[derive(Clone, Debug, Eq, Ord, PartialEq, PartialOrd, Serialize)]
pub struct Location {
    pub path: String,
    pub range: SourceRange,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub role: Option<&'static str>,
}

#[derive(Debug, Serialize)]
pub struct Suppression {
    pub rule_id: &'static str,
    pub path: String,
    pub range: SourceRange,
    pub reason: String,
    pub status: &'static str,
    pub matches: Vec<String>,
}

#[derive(Debug, Serialize)]
pub struct ReportError {
    pub code: &'static str,
    pub message: String,
    pub location: Option<Location>,
}

#[derive(Debug, Default, Serialize)]
pub struct Summary {
    pub findings: usize,
    pub blocking_findings: usize,
    pub suppressed_findings: usize,
    pub stale_suppressions: usize,
    pub skip_reasons: BTreeMap<&'static str, usize>,
    pub exit_code: u8,
}

impl Default for Report {
    fn default() -> Self {
        Self {
            schema_version: 1,
            tool_version: env!("CARGO_PKG_VERSION"),
            mode: "check",
            config_digest: None,
            active_config: None,
            coverage: Coverage {
                scope: "project",
                ..Coverage::default()
            },
            findings: Vec::new(),
            suppressions: Vec::new(),
            errors: Vec::new(),
            summary: Summary::default(),
            project: None,
            comparison: None,
            waived: None,
            dependencies: BTreeMap::new(),
            cycle_suppression_contexts: BTreeMap::new(),
        }
    }
}

impl Report {
    pub fn failed(code: &'static str, message: String) -> Self {
        let mut report = Self::default();
        report.errors.push(ReportError {
            code,
            message,
            location: None,
        });
        report.finish();
        report
    }

    pub(crate) fn finish(&mut self) {
        let threshold = self
            .active_config
            .as_ref()
            .map_or(Severity::Warning, |config| config.fail_on);
        self.coverage.complete = self.errors.is_empty()
            && self.coverage.partial_files == 0
            && self.coverage.skipped_files == 0;
        self.summary.findings = self.findings.len();
        self.summary.blocking_findings = self
            .findings
            .iter()
            .filter(|finding| finding.blocking && finding.severity >= threshold)
            .count();
        self.summary.suppressed_findings = self
            .suppressions
            .iter()
            .map(|suppression| suppression.matches.len())
            .sum();
        self.summary.stale_suppressions = self
            .suppressions
            .iter()
            .filter(|suppression| suppression.status == "stale")
            .count();
        self.summary.exit_code = if !self.errors.is_empty() {
            2
        } else if self.summary.blocking_findings > 0 {
            1
        } else {
            0
        };
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::{digest, Overrides, Settings};
    use crate::source::Coordinates;

    #[test]
    fn synthetic_eligible_rule_exercises_enforcement_precedence() {
        let settings = Settings::new("", "", Overrides::default()).unwrap();
        let mut report = Report {
            config_digest: Some(digest(&serde_json::to_vec(&settings.active).unwrap())),
            active_config: Some(settings.active),
            coverage: Coverage {
                scope: "project",
                eligible_files: 1,
                analyzed_files: 1,
                eligible_bytes: 1,
                analyzed_bytes: 1,
                stages: StageCounts {
                    raw_parse: 1,
                    ..StageCounts::default()
                },
                ..Coverage::default()
            },
            findings: vec![Finding {
                rule_id: "internal.fixture",
                rule_version: 1,
                severity: Severity::Warning,
                confidence: "high",
                blocking: true,
                path: "fixture.cpp".to_owned(),
                range: Coordinates::new("x").range(0..1),
                message: "synthetic finding",
                evidence: vec!["explicit synthetic evidence".into()],
                related_locations: vec![],
                base_locations: vec![],
                suggestion: "resolve the synthetic finding",
                legitimate_if: "used in a test",
                fingerprint: "0".repeat(64),
            }],
            ..Report::default()
        };
        report.finish();
        assert_eq!(report.summary.exit_code, 1);
        let golden = include_str!("../../slopjeger-cli/tests/fixtures/golden/blocking.json");
        assert_eq!(
            format!("{}\n", serde_json::to_string_pretty(&report).unwrap()),
            golden
        );
        report.active_config.as_mut().unwrap().fail_on = Severity::Error;
        report.finish();
        assert_eq!(report.summary.exit_code, 0);
        report.active_config.as_mut().unwrap().fail_on = Severity::Warning;
        report.errors.push(ReportError {
            code: "fixture_error",
            message: "synthetic operational error".into(),
            location: None,
        });
        report.finish();
        assert_eq!(report.summary.exit_code, 2);
    }
}
