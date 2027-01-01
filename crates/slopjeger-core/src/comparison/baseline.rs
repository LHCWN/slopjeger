use super::{
    add_error, coverage_gap, finish, group, observations, peer_coverage_gap, scan_recorded, Audit,
    Key, State, IDENTITY_VERSION,
};
use crate::config::Settings;
use crate::diagnostic::Report;
use crate::engine::{history_requires_diff, ScanOptions};
use crate::rules;
use crate::source::{ExternalHeaders, FilesystemSnapshot};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};
use std::fs::File;
use std::io::{self, Read, Write};
use std::path::Path;

const BASELINE_FILE_BYTES: u64 = 16 * 1024 * 1024;

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct Baseline {
    schema_version: u32,
    identity_version: String,
    tool_version: String,
    config_digest: String,
    scope: Vec<String>,
    rules: BTreeMap<String, u32>,
    occurrences: Vec<Entry>,
}

#[derive(Deserialize, Serialize, PartialEq, Eq, PartialOrd, Ord)]
#[serde(deny_unknown_fields)]
struct Entry {
    path: String,
    rule_id: String,
    identity: String,
    evidence_paths: Vec<String>,
}

impl Baseline {
    fn load(location: &Path) -> io::Result<Self> {
        let file = File::open(location)?;
        check_size(file.metadata()?.len())?;
        // Read one extra byte to detect growth after the metadata check.
        let mut bytes = Vec::new();
        file.take(BASELINE_FILE_BYTES + 1).read_to_end(&mut bytes)?;
        check_size(bytes.len() as u64)?;
        serde_json::from_slice(&bytes).map_err(io::Error::from)
    }

    fn for_report(snapshot: &FilesystemSnapshot, report: &Report) -> Self {
        Self {
            schema_version: 1,
            identity_version: IDENTITY_VERSION.to_owned(),
            tool_version: report.tool_version.to_owned(),
            config_digest: report.config_digest.clone().unwrap_or_default(),
            scope: snapshot.selection(),
            rules: report
                .active_config
                .iter()
                .flat_map(|config| config.rules.keys())
                .filter_map(|id| rules::get(id))
                .map(|rule| (rule.id.to_owned(), rule.version))
                .collect(),
            occurrences: Vec::new(),
        }
    }

    fn validate(&self, expected: &Self) -> Result<(), &'static str> {
        if self.schema_version != expected.schema_version
            || self.identity_version != expected.identity_version
            || self.tool_version != expected.tool_version
        {
            return Err("baseline schema, identity or tool version is incompatible");
        }
        if !is_digest(&self.config_digest)
            || self.config_digest != expected.config_digest
            || self.scope != expected.scope
            || self.rules != expected.rules
        {
            return Err(
                "baseline scope, rule versions or effective settings differ from this scan",
            );
        }
        if !self.occurrences.is_sorted()
            || self.occurrences.iter().any(|entry| {
                !self.rules.contains_key(&entry.rule_id)
                    || !is_digest(&entry.identity)
                    || !source_path(&entry.path)
                    || !entry.evidence_paths.is_sorted()
                    || entry.evidence_paths.iter().any(|path| !source_path(path))
                    || !self.scope.is_empty()
                        && !self.scope.iter().any(|scope| {
                            entry.path == *scope
                                || entry
                                    .path
                                    .strip_prefix(scope)
                                    .is_some_and(|rest| rest.starts_with('/'))
                        })
            })
        {
            return Err("baseline contains invalid occurrence records");
        }
        Ok(())
    }

    fn persist(&self, location: &Path) -> io::Result<()> {
        let parent = location
            .parent()
            .filter(|parent| !parent.as_os_str().is_empty())
            .unwrap_or(Path::new("."));
        let mut file = tempfile::NamedTempFile::new_in(parent)?;
        serde_json::to_writer_pretty(&mut file, self)?;
        writeln!(file)?;
        check_size(file.as_file().metadata()?.len())?;
        file.as_file().sync_all()?;
        file.persist(location)?;
        Ok(())
    }
}

fn check_size(size: u64) -> io::Result<()> {
    if size > BASELINE_FILE_BYTES {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            format!("baseline exceeds the {BASELINE_FILE_BYTES}-byte limit"),
        ));
    }
    Ok(())
}

fn is_digest(text: &str) -> bool {
    text.len() == 64
        && text
            .bytes()
            .all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte))
}

fn source_path(path: &str) -> bool {
    !path.contains(['\\', '\0'])
        && path
            .split('/')
            .all(|component| !matches!(component, "" | "." | ".."))
}

pub fn write_baseline(
    snapshot: &FilesystemSnapshot,
    settings: &Settings,
    options: ScanOptions,
    location: &Path,
) -> Report {
    if let Some(mut report) = history_requires_diff(settings) {
        report.mode = "baseline_write";
        return report;
    }
    let headers = ExternalHeaders::new(&settings.external_include_paths);
    let (mut report, sources) = scan_recorded(snapshot, &headers, settings, options);
    report.mode = "baseline_write";
    if !report.errors.is_empty() {
        return report;
    }
    if !report.coverage.complete {
        add_error(
            &mut report,
            "baseline_write_failed",
            "recording a baseline requires complete coverage".into(),
        );
        report.finish();
        return report;
    }
    let mut baseline = Baseline::for_report(snapshot, &report);
    let visible: Vec<_> = observations(&mut report, &sources, &BTreeMap::new(), None)
        .into_iter()
        .filter(|site| !site.suppressed)
        .collect();
    if visible.iter().any(|site| site.key.identity.is_none()) {
        add_error(
            &mut report,
            "baseline_write_failed",
            "a finding has no stable source identity".into(),
        );
    } else {
        baseline.occurrences = visible
            .iter()
            .map(|site| Entry {
                path: site.key.path.clone(),
                rule_id: site.key.rule_id.to_owned(),
                identity: site.key.identity.clone().unwrap(),
                evidence_paths: site
                    .evidence_paths()
                    .filter(|path| *path != site.key.path)
                    .collect::<BTreeSet<_>>()
                    .into_iter()
                    .map(str::to_owned)
                    .collect(),
            })
            .collect();
        baseline.occurrences.sort_unstable();
        if let Err(error) = baseline.persist(location) {
            add_error(&mut report, "baseline_write_failed", error.to_string());
        }
    }
    report.findings = visible.into_iter().map(|site| site.finding).collect();
    report.finish();
    report
}

pub fn check_baseline(
    snapshot: &FilesystemSnapshot,
    settings: &Settings,
    options: ScanOptions,
    location: &Path,
) -> Report {
    if let Some(mut report) = history_requires_diff(settings) {
        report.mode = "baseline";
        return report;
    }
    let baseline = match Baseline::load(location) {
        Ok(baseline) => baseline,
        Err(error) => {
            let mut report = Report::failed("invalid_baseline", error.to_string());
            report.mode = "baseline";
            return report;
        }
    };
    let headers = ExternalHeaders::new(&settings.external_include_paths);
    let (mut report, sources) = scan_recorded(snapshot, &headers, settings, options);
    report.mode = "baseline";
    if let Err(message) = baseline.validate(&Baseline::for_report(snapshot, &report)) {
        add_error(&mut report, "invalid_baseline", message.into());
        report.finish();
        return report;
    }
    let missing: BTreeSet<_> = baseline
        .occurrences
        .iter()
        .filter(|entry| !sources.known.contains(&entry.path))
        .map(|entry| (entry.rule_id.clone(), entry.identity.clone()))
        .collect();
    let mut previous = group(baseline.occurrences.into_iter().map(|entry| {
        let key = Key {
            path: entry.path,
            rule_id: rules::get(&entry.rule_id).expect("validated rule").id,
            identity: Some(entry.identity),
        };
        (key, entry.evidence_paths)
    }));
    let mut audit = Audit::default();
    let mut visible = Vec::new();
    for (key, current) in group(
        observations(&mut report, &sources, &BTreeMap::new(), None)
            .into_iter()
            .map(|site| (site.key.clone(), site)),
    ) {
        let prior = previous.remove(&key).unwrap_or_default();
        let state = if !prior.is_empty() && prior.len() == current.len() {
            State::Baselined
        } else {
            let possible_move = key.identity.as_ref().is_some_and(|identity| {
                missing.contains(&(key.rule_id.to_owned(), identity.clone()))
            });
            if key.identity.is_none()
                || !prior.is_empty()
                || possible_move
                || current.iter().any(|site| site.finding.confidence == "low")
            {
                State::Uncertain
            } else {
                State::Introduced
            }
        };
        audit.record(&key, state, prior.len(), &[], current, &mut visible);
    }
    for (key, unused) in previous {
        let unverified = if coverage_gap(&report, &key.path, key.rule_id)
            || peer_coverage_gap(&report, settings, &key.path, key.rule_id)
        {
            unused.len()
        } else {
            unused
                .iter()
                .filter(|paths| {
                    paths
                        .iter()
                        .any(|path| coverage_gap(&report, path, key.rule_id))
                })
                .count()
        };
        if unverified > 0 {
            audit.record(
                &key,
                State::Uncertain,
                unverified,
                &[],
                Vec::new(),
                &mut visible,
            );
        }
        if unverified < unused.len() {
            audit.record(
                &key,
                State::Stale,
                unused.len() - unverified,
                &[],
                Vec::new(),
                &mut visible,
            );
        }
    }
    finish(report, audit, visible)
}
