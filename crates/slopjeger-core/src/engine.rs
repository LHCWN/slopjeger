mod semantic;
mod suppression;

use crate::config::{digest, Settings, MAX_WORKERS};
use crate::diagnostic::{CoverageIssue, Finding, Location, Report, ReportError, Suppression};
use crate::frontend::parse_cpp;
use crate::frontend::preprocess::Preprocessor;
use crate::project::{self, policy::Enabled, Fragment};
use crate::rules::{self, Rule, Syntax};
use crate::source::{
    display_path, display_path_bytes, AnalysisInputs, Coordinates, ExternalHeaders, GitSnapshots,
    Inventory, Snapshot, SourceEntry,
};
use std::collections::BTreeSet;
use std::ffi::OsStr;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};

#[derive(Debug, Clone, Copy)]
pub struct ScanOptions {
    pub workers: usize,
    pub partial_selection: bool,
}

impl Default for ScanOptions {
    fn default() -> Self {
        Self {
            workers: 1,
            partial_selection: false,
        }
    }
}

/// Full scans of the two inputs to a Git comparison under one analysis plan.
pub struct GitScan {
    pub snapshots: GitSnapshots,
    pub base: Report,
    pub worktree: Report,
}

pub fn scan_git_snapshots(
    root: &Path,
    revision: &OsStr,
    paths: &[PathBuf],
    settings: &Settings,
    workers: usize,
) -> Result<GitScan, Box<Report>> {
    if let Some(report) = history_requires_diff(settings) {
        return Err(Box::new(report));
    }
    let snapshots = open_git(root, revision, paths)?;
    let options = git_options(&snapshots, workers);
    let headers = ExternalHeaders::shared(&settings.external_include_paths);
    let scan_side = |source| {
        scan_inner(
            &AnalysisInputs {
                source,
                headers: &headers,
                entry_paths: settings.entry_paths.as_ref(),
            },
            settings,
            options,
            false,
        )
    };
    let mut base = scan_side(snapshots.base() as &dyn Snapshot);
    let mut worktree = scan_side(snapshots.worktree());
    base.coverage.stages.git = 1;
    worktree.coverage.stages.git = 1;
    Ok(GitScan {
        snapshots,
        base,
        worktree,
    })
}

pub(crate) fn open_git(
    root: &Path,
    revision: &OsStr,
    paths: &[PathBuf],
) -> Result<GitSnapshots, Box<Report>> {
    let mut snapshots = GitSnapshots::open(root, revision)
        .map_err(|error| Box::new(Report::failed("git_snapshot_failed", error.to_string())))?;
    snapshots
        .select(paths)
        .map_err(|error| Box::new(Report::failed("invalid_selection", error.to_string())))?;
    Ok(snapshots)
}

pub(crate) fn git_options(snapshots: &GitSnapshots, workers: usize) -> ScanOptions {
    ScanOptions {
        workers,
        partial_selection: snapshots.worktree().is_partial_selection(),
    }
}

pub fn scan(snapshot: &dyn Snapshot, settings: &Settings, options: ScanOptions) -> Report {
    history_requires_diff(settings).unwrap_or_else(|| {
        let headers = ExternalHeaders::new(&settings.external_include_paths);
        let snapshot = AnalysisInputs {
            source: snapshot,
            headers: &headers,
            entry_paths: settings.entry_paths.as_ref(),
        };
        scan_inner(&snapshot, settings, options, false)
    })
}

pub(crate) fn history_requires_diff(settings: &Settings) -> Option<Report> {
    settings
        .active
        .rules
        .keys()
        .find(|id| rules::requires_diff(id))
        .map(|id| {
            Report::failed(
                "invalid_request",
                format!("{id} requires --diff <revision>"),
            )
        })
}

pub(crate) fn scan_inner(
    snapshot: &dyn Snapshot,
    settings: &Settings,
    options: ScanOptions,
    capture_waived: bool,
) -> Report {
    if !(1..=MAX_WORKERS).contains(&options.workers) {
        return Report::failed(
            "invalid_request",
            format!("worker count must be in 1..={MAX_WORKERS}"),
        );
    }
    let mut report = Report {
        waived: capture_waived.then(Vec::new),
        active_config: Some(settings.active.clone()),
        config_digest: Some(digest(
            &serde_json::to_vec(&settings.active).expect("serializable settings"),
        )),
        ..Report::default()
    };
    if options.partial_selection {
        report.coverage.scope = "selection";
    }
    let mut inventory = match snapshot.inventory(&settings.exclusions, &settings.active.extensions)
    {
        Ok(inventory) => inventory,
        Err(error) => {
            report.errors.push(ReportError {
                code: "inventory_failed",
                message: error.to_string(),
                location: None,
            });
            report.finish();
            return report;
        }
    };
    inventory
        .files
        .sort_unstable_by_key(|entry| display_path(&entry.path));
    inventory
        .excluded
        .sort_unstable_by(|left, right| left.path.cmp(&right.path));
    let selection: Vec<_> = rules::catalog()
        .iter()
        .filter(|rule| rule.syntax.is_some() && settings.active.rules.contains_key(rule.id))
        .collect();
    let local = rules::catalog()
        .iter()
        .any(|rule| rule.local.is_some() && settings.active.rules.contains_key(rule.id));
    let project = Enabled::new(settings);
    let requires_project_scope = project.conventions
        || settings
            .active
            .rules
            .keys()
            .any(|id| project::policy::is_history_rule(id));
    report.coverage.excluded_files_or_directories = inventory.excluded.len();
    report.coverage.excluded = std::mem::take(&mut inventory.excluded);
    report
        .errors
        .extend(inventory.discovery_errors.iter().map(|error| ReportError {
            code: "source_discovery_failed",
            message: error.message.clone(),
            location: None,
        }));
    report
        .coverage
        .issues
        .extend(inventory.discovery_errors.iter().map(|error| {
            let raw_path = error.path.as_deref().filter(|path| !path.is_empty());
            CoverageIssue {
                path: raw_path.map_or_else(|| ".".into(), display_path_bytes),
                reason: "source_discovery_failed",
                bytes: 0,
                location: None,
                test_path: raw_path.is_some_and(|path| settings.gtest_paths.includes_raw(path)),
            }
        }));
    let reason = "unsupported_git_path";
    for source in &inventory.unrepresentable {
        let path = display_path_bytes(&source.path);
        if source.size.is_none() {
            report.errors.push(ReportError {
                code: "source_read_failed",
                message: format!("missing Git blob for {path}"),
                location: None,
            });
        }
        report.coverage.issues.push(CoverageIssue {
            path,
            reason,
            bytes: source.size.unwrap_or_default(),
            location: None,
            test_path: settings.gtest_paths.includes_raw(&source.path),
        });
    }
    report.coverage.skipped_files = inventory.unrepresentable.len();
    report.coverage.skipped_bytes = inventory
        .unrepresentable
        .iter()
        .filter_map(|source| source.size)
        .sum();
    if report.coverage.skipped_files > 0 {
        report
            .summary
            .skip_reasons
            .insert(reason, report.coverage.skipped_files);
    }
    report.coverage.eligible_files = inventory.files.len() + report.coverage.skipped_files;
    report.coverage.eligible_bytes =
        inventory.files.iter().map(|entry| entry.size).sum::<u64>() + report.coverage.skipped_bytes;
    report.coverage.empty_scope = report.coverage.eligible_files == 0;
    let preprocessor = (local || project.any()).then(|| {
        Preprocessor::new(snapshot, &inventory)
            .with_context_paths(&settings.exclusions, &settings.active.extensions)
            .share_angle_search(&settings.context)
    });
    let analyze_file = |file: &SourceEntry| {
        let preprocessor = preprocessor
            .as_ref()
            .filter(|_| local || project.for_path(settings, &file.path).any());
        let mut record = analyze(snapshot, file, settings, &selection, preprocessor);
        if !project.any() {
            suppression::apply(settings, &mut record, capture_waived);
        }
        record
    };
    let workers = options.workers.clamp(1, inventory.files.len().max(1));
    let mut records = if workers == 1 {
        inventory.files.iter().map(analyze_file).collect()
    } else {
        let next = AtomicUsize::new(0);
        let files = &inventory.files;
        std::thread::scope(|scope| {
            let jobs = (0..workers)
                .map(|_| {
                    scope.spawn(|| {
                        let mut records = Vec::new();
                        while let Some(file) = files.get(next.fetch_add(1, Ordering::Relaxed)) {
                            records.push(analyze_file(file));
                        }
                        records
                    })
                })
                .collect::<Vec<_>>();
            jobs.into_iter()
                .flat_map(|job| job.join().expect("analysis worker completed"))
                .collect::<Vec<_>>()
        })
    };
    if options.partial_selection && requires_project_scope {
        if let Some(record) = records.iter_mut().min_by(|a, b| a.path.cmp(&b.path)) {
            record.reasons.insert("incomplete_project_scope");
        }
    }
    if project.any() {
        analyze_project(
            &mut records,
            &inventory,
            &mut report,
            settings,
            project,
            options.partial_selection,
        );
    }
    for mut record in records {
        if project.any() {
            suppression::apply(settings, &mut record, capture_waived);
        }
        record.merge(&mut report);
    }
    report.findings.sort_unstable_by(|left, right| {
        (
            &left.path,
            left.range.start_byte,
            left.range.end_byte,
            left.rule_id,
            &left.fingerprint,
        )
            .cmp(&(
                &right.path,
                right.range.start_byte,
                right.range.end_byte,
                right.rule_id,
                &right.fingerprint,
            ))
    });
    report.suppressions.sort_unstable_by(|left, right| {
        (&left.path, left.range.start_byte).cmp(&(&right.path, right.range.start_byte))
    });
    report
        .coverage
        .issues
        .sort_unstable_by(|left, right| coverage_issue_key(left).cmp(&coverage_issue_key(right)));
    report
        .coverage
        .issues
        .dedup_by(|left, right| coverage_issue_key(left) == coverage_issue_key(right));
    report
        .errors
        .sort_unstable_by(|left, right| match (&left.location, &right.location) {
            (Some(left), Some(right)) => {
                (&left.path, left.range.start_byte).cmp(&(&right.path, right.range.start_byte))
            }
            (Some(_), None) => std::cmp::Ordering::Less,
            (None, Some(_)) => std::cmp::Ordering::Greater,
            (None, None) => (left.code, &left.message).cmp(&(right.code, &right.message)),
        });
    report.finish();
    report
}

fn analyze_project(
    records: &mut [FileReport],
    inventory: &Inventory,
    report: &mut Report,
    settings: &Settings,
    enabled: Enabled,
    partial_selection: bool,
) {
    let indices = records
        .iter()
        .enumerate()
        .map(|(index, record)| (record.path.clone(), index))
        .collect::<std::collections::BTreeMap<_, _>>();
    let mut family_complete = Vec::new();
    if enabled.conventions {
        let unavailable: Vec<_> = inventory
            .files
            .iter()
            .filter(|file| {
                let record = &records[indices[&display_path(&file.path)]];
                record.skipped
                    || record
                        .project
                        .as_ref()
                        .is_none_or(|fragment| !fragment.parsed_cleanly)
            })
            .collect();
        family_complete.extend(settings.families.iter().map(|family| {
            !partial_selection
                && !inventory.discovery_errors.iter().any(|error| {
                    error.path.as_deref().is_none_or(|path| {
                        let in_family = if error.subtree {
                            family.paths.could_include_subtree(path)
                        } else {
                            family.paths.includes_raw(path)
                        };
                        in_family
                            && !family.adapters.includes_raw(path)
                            && !settings.gtest_paths.includes_raw(path)
                    })
                })
                && !unavailable.iter().any(|file| {
                    family.paths.includes(&file.path)
                        && !family.adapters.includes(&file.path)
                        && !settings.gtest_paths.includes(&file.path)
                })
                && !inventory.unrepresentable.iter().any(|file| {
                    family.paths.includes_raw(&file.path)
                        && !family.adapters.includes_raw(&file.path)
                        && !settings.gtest_paths.includes_raw(&file.path)
                })
        }));
    }
    let mut fragments: Vec<_> = records
        .iter_mut()
        .filter_map(|record| record.project.take().map(|fragment| *fragment))
        .collect();
    report.coverage.stages.project_index = fragments.len();
    report.coverage.stages.recovered_index = fragments
        .iter()
        .filter(|fragment| fragment.recovered)
        .count();
    let mut architecture_comments = Vec::new();
    for fragment in &mut fragments {
        let index = indices[fragment.entry()];
        for (reason, location) in std::mem::take(&mut fragment.issues) {
            records[index].issue(reason, Some(location));
        }
        if !fragment.architecture_comments.is_empty() {
            architecture_comments.push((
                fragment.entry().to_owned(),
                std::mem::take(&mut fragment.architecture_comments),
            ));
        }
    }
    let complete = !partial_selection
        && inventory.discovery_errors.is_empty()
        && inventory.unrepresentable.is_empty()
        && records
            .iter()
            .all(|record| !record.skipped && record.reasons.is_empty() && record.issues.is_empty());
    let analysis = project::finish(
        fragments,
        settings,
        enabled,
        complete,
        &family_complete,
        &indices.keys().cloned().collect(),
    );
    report.project = Some(analysis.report);
    for (entry, site) in analysis.overlaps {
        records[indices[&entry]].issue("ambiguous_component", Some(site));
    }
    for finding in analysis.findings {
        if let Some(&index) = indices.get(&finding.path) {
            records[index].findings.push(finding);
        }
    }
    suppression::apply_architecture(
        records,
        &indices,
        architecture_comments,
        analysis.architecture,
        report,
    );
}

fn coverage_issue_key(issue: &CoverageIssue) -> (&str, &str, Option<(&str, usize, usize)>) {
    let site = issue.location.as_ref().map(|location| {
        (
            location.path.as_str(),
            location.range.start_byte,
            location.range.end_byte,
        )
    });
    (&issue.path, issue.reason, site)
}

struct FileReport {
    path: String,
    test_path: bool,
    size: u64,
    parsed: bool,
    preprocessed: bool,
    project: Option<Box<Fragment>>,
    skipped: bool,
    reasons: BTreeSet<&'static str>,
    issues: Vec<CoverageIssue>,
    findings: Vec<Finding>,
    waived: Vec<Finding>,
    suppressions: Vec<Suppression>,
    errors: Vec<ReportError>,
}

impl FileReport {
    fn issue(&mut self, reason: &'static str, location: Option<Location>) {
        self.issues.push(CoverageIssue {
            path: self.path.clone(),
            reason,
            bytes: self.size,
            location,
            test_path: self.test_path,
        });
    }

    fn skip(mut self, reason: &'static str) -> Self {
        self.skipped = true;
        self.reasons.insert(reason);
        self
    }

    fn merge(self, report: &mut Report) {
        let coverage = &mut report.coverage;
        coverage.stages.raw_parse += usize::from(self.parsed);
        coverage.stages.preprocessing += usize::from(self.preprocessed);
        if self.skipped {
            coverage.skipped_files += 1;
            coverage.skipped_bytes += self.size;
        } else if self.reasons.is_empty() && self.issues.is_empty() {
            coverage.analyzed_files += 1;
            coverage.analyzed_bytes += self.size;
        } else {
            coverage.partial_files += 1;
            coverage.partial_bytes += self.size;
        }
        for reason in self.reasons {
            coverage.issues.push(CoverageIssue {
                path: self.path.clone(),
                reason,
                bytes: self.size,
                location: None,
                test_path: self.test_path,
            });
            if self.skipped {
                *report.summary.skip_reasons.entry(reason).or_default() += 1;
            }
        }
        coverage.issues.extend(self.issues);
        report.findings.extend(self.findings);
        if let Some(waived) = &mut report.waived {
            waived.extend(self.waived);
        }
        report.suppressions.extend(self.suppressions);
        report.errors.extend(self.errors);
    }

    fn read_failed(mut self, error: io::Error) -> Self {
        self.errors.push(ReportError {
            code: "source_read_failed",
            message: format!("could not read {}: {error}", self.path),
            location: None,
        });
        self.skip("read_failed")
    }
}

fn analyze(
    snapshot: &dyn Snapshot,
    entry: &SourceEntry,
    settings: &Settings,
    selection: &[&Rule],
    preprocessor: Option<&Preprocessor<'_>>,
) -> FileReport {
    let mut result = FileReport {
        path: display_path(&entry.path),
        test_path: settings.gtest_paths.includes(&entry.path),
        size: entry.size,
        parsed: false,
        preprocessed: false,
        project: None,
        skipped: false,
        reasons: BTreeSet::new(),
        issues: Vec::new(),
        findings: Vec::new(),
        waived: Vec::new(),
        suppressions: Vec::new(),
        errors: Vec::new(),
    };
    if entry.size > settings.active.max_file_bytes {
        return result.skip("file_byte_limit");
    }
    let bytes = match snapshot.read(entry) {
        Ok(bytes) if bytes.len() as u64 == entry.size => bytes,
        Ok(_) => {
            return result.read_failed(io::Error::other("byte count does not match inventory"))
        }
        Err(error) => return result.read_failed(error),
    };
    let Ok(text) = std::str::from_utf8(&bytes) else {
        return result.skip("invalid_utf8");
    };
    let raw = !selection.is_empty()
        || settings
            .active
            .rules
            .contains_key(rules::ASSERTION_REGRESSION)
            && rules::gtest_candidate(text, result.test_path);
    let semantic_parsed = preprocessor.is_some_and(|preprocessor| {
        semantic::analyze(
            preprocessor,
            entry,
            text,
            settings,
            &mut result,
            selection,
            raw,
        )
    });
    if !semantic_parsed || raw {
        result.parsed = true;
        let Some(tree) = parse_cpp(&bytes) else {
            return result.skip("parser_unavailable");
        };
        analyze_syntax(
            tree.root_node(),
            text,
            settings,
            selection,
            &mut result,
            semantic_parsed,
        );
    }
    if semantic_parsed && raw {
        // The recovered tree and the raw tree can both see the same original
        // syntax. Keep the strongest observation before applying waivers.
        let site = |finding: &Finding| {
            (
                finding.rule_id,
                finding.range.start_byte,
                finding.range.end_byte,
            )
        };
        result
            .findings
            .sort_by_key(|finding| (site(finding), finding.confidence != "high"));
        result.findings.dedup_by_key(|finding| site(finding));
    }
    result
}

fn analyze_syntax(
    root: tree_sitter::Node<'_>,
    text: &str,
    settings: &Settings,
    selection: &[&Rule],
    result: &mut FileReport,
    semantic_parsed: bool,
) {
    if root.has_error() {
        result.reasons.insert("parse_error");
    }

    let syntax = if selection
        .iter()
        .any(|rule| rule.id == "tests.trivial-assertion")
        && rules::gtest_candidate(text, result.test_path)
    {
        rules::gtest_context(root, text, result.test_path)
    } else {
        Syntax {
            text,
            gtest_from: None,
            gtest_overrides: Vec::new(),
        }
    };
    let coordinates = Coordinates::new(text);
    let mut pending = vec![root];
    while let Some(node) = pending.pop() {
        if node.is_error() {
            continue;
        }
        if rules::is_conditional(node.kind()) {
            result.reasons.insert("conditional_source");
            continue;
        }
        if node.kind().starts_with("preproc_") {
            continue;
        }
        if node.kind() == "comment" {
            suppression::collect(node.byte_range(), text, &coordinates, result, |id| {
                !semantic_parsed
                    || id.is_some_and(|id| {
                        rules::get(id).is_some_and(|rule| {
                            rule.local.is_none() && !project::policy::is_project_rule(id)
                        })
                    })
            });
            continue;
        }
        for rule in selection {
            let Some(check) = &rule.syntax else { continue };
            if check.node_kind != node.kind() || node.has_error() {
                continue;
            }
            if let Some(observation) = (check.observe)(node, &syntax) {
                let primary = Location {
                    path: result.path.clone(),
                    range: coordinates.range(observation.range),
                    role: None,
                };
                let related_locations = observation
                    .related
                    .into_iter()
                    .map(|range| Location {
                        path: result.path.clone(),
                        range: coordinates.range(range),
                        role: None,
                    })
                    .collect();
                result.findings.push(syntax_finding(
                    settings,
                    rule,
                    primary,
                    related_locations,
                    true,
                ));
            }
        }
        pending.extend(rules::children(node).filter(|child| child.is_named()));
    }
}

fn syntax_finding(
    settings: &Settings,
    rule: &Rule,
    primary: Location,
    related_locations: Vec<Location>,
    verified: bool,
) -> Finding {
    let identity = format!(
        "{}:{}:{}:{}:{}",
        primary.path, rule.id, rule.version, primary.range.start_byte, primary.range.end_byte
    );
    Finding {
        rule_id: rule.id,
        rule_version: rule.version,
        severity: rule.severity,
        confidence: if verified { "high" } else { "low" },
        blocking: verified && settings.active.rules[rule.id].blocking,
        path: primary.path,
        range: primary.range,
        message: rule.description,
        evidence: rule
            .evidence
            .iter()
            .map(|text| (*text).to_owned())
            .collect(),
        related_locations,
        base_locations: Vec::new(),
        suggestion: rule.suggestion,
        legitimate_if: rule.legitimate_if,
        fingerprint: digest(identity.as_bytes()),
    }
}
