use super::{suppression, syntax_finding, FileReport};
use crate::config::{digest, Settings};
use crate::diagnostic::{Finding, Location, ReportError};
use crate::frontend::lookup::Lookup;
use crate::frontend::preprocess::{
    CoverageReason, Limits, Origin, Preprocessor, SourceSpan, TranslationUnit,
};
use crate::project::{
    self,
    policy::{Enabled, ARCHITECTURE, NEW_CYCLE},
};
use crate::rules::{self, LocalContext, LocalObservation, Rule, Syntax};
use crate::source::{display_path, Coordinates, SourceEntry};
use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;
use std::sync::Arc;

pub(super) fn analyze(
    preprocessor: &Preprocessor<'_>,
    entry: &SourceEntry,
    text: &str,
    settings: &Settings,
    result: &mut FileReport,
    syntax_rules: &[&Rule],
    syntax_enabled: bool,
) -> bool {
    result.preprocessed = true;
    let unit = preprocessor.run_with_entry(
        &entry.path,
        &settings.context,
        Limits {
            file_bytes: settings.active.max_file_bytes,
            ..Limits::default()
        },
        text,
    );
    let mut locations = Locations {
        unit: &unit,
        coordinates: BTreeMap::new(),
    };
    let recovered = !unit.is_complete();
    for gap in unit.coverage_gaps() {
        let location = locations.get(&gap.at, None);
        if gap.reason == CoverageReason::ReadFailed
            && !result
                .errors
                .iter()
                .any(|error| error.code == "source_read_failed")
        {
            result.errors.push(ReportError {
                code: "source_read_failed",
                message: format!(
                    "could not read all preprocessing inputs for {}",
                    result.path
                ),
                location: location.clone(),
            });
        }
        result.issue(preprocess_reason(gap.reason), location);
    }
    let lookup = match Lookup::for_scan(&unit) {
        Ok(lookup) => lookup,
        Err(_) => {
            result.reasons.insert("parser_unavailable");
            return false;
        }
    };
    let root = lookup.tree().root_node();
    if root.has_error() {
        result.reasons.insert("parse_error");
    }
    let context = LocalContext {
        unit: &unit,
        lookup: &lookup,
        registry: &settings.registry,
        test_path: result.test_path,
    };
    for (rule, check) in rules::catalog().iter().filter_map(|rule| {
        settings
            .active
            .rules
            .contains_key(rule.id)
            .then_some((rule, rule.local?))
    }) {
        for LocalObservation { primary, outcome } in check(&context) {
            let primary = locations.get(&primary, None).expect("entry origin");
            match outcome {
                Ok(details) => {
                    let mut related_locations = Vec::new();
                    for witness in details.related {
                        locations.origin(&witness.origin, witness.role, &mut related_locations);
                    }
                    let identity = format!(
                        "{}:{}:{}:{}:{}",
                        primary.path,
                        rule.id,
                        rule.version,
                        primary.range.start_byte,
                        primary.range.end_byte
                    );
                    result.findings.push(Finding {
                        rule_id: rule.id,
                        rule_version: rule.version,
                        severity: rule.severity,
                        confidence: if recovered { "low" } else { "high" },
                        blocking: !recovered && settings.active.rules[rule.id].blocking,
                        path: primary.path,
                        range: primary.range,
                        message: rule.description,
                        evidence: details.evidence,
                        related_locations,
                        base_locations: Vec::new(),
                        suggestion: rule.suggestion,
                        legitimate_if: rule.legitimate_if,
                        fingerprint: digest(identity.as_bytes()),
                    });
                }
                Err(reason) if !recovered => result.issue(reason, Some(primary)),
                Err(_) => (),
            }
        }
    }

    let project = Enabled::new(settings).for_path(settings, &entry.path);
    if project.any() {
        result.project = Some(Box::new(project::extract(
            &unit,
            &lookup,
            settings,
            project,
            &mut |origin| {
                let span = origin
                    .expansion
                    .as_ref()
                    .map(|expansion| &expansion.invocation)
                    .or(origin.spelling.as_ref())?;
                let primary = locations.get(span, None)?;
                let mut related = Vec::new();
                if let Some(expansion) = &origin.expansion {
                    related.extend(locations.get(&expansion.invocation, Some("macro_invocation")));
                    if let Some(replacement) = &expansion.replacement {
                        related.extend(locations.get(replacement, Some("macro_replacement")));
                    }
                }
                Some((primary, related))
            },
        )));
    }

    // Keep architecture directives with the translation unit that observed
    // them. Included headers may have different active comments per entry.
    let mut include_lines = BTreeMap::<_, BTreeSet<_>>::new();
    if recovered && project.architecture {
        for include in &unit.includes {
            if let Some(site) = locations.get(&include.literal, None) {
                include_lines
                    .entry(site.path)
                    .or_default()
                    .insert(site.range.start.line);
            }
        }
    }
    let mut pending = vec![root];
    let syntax = Syntax {
        text: unit.text(),
        gtest_from: None,
        gtest_overrides: Vec::new(),
    };
    while let Some(node) = pending.pop() {
        if node.is_error() {
            continue;
        }
        if node.kind() != "comment" {
            pending.extend(rules::children(node).filter(|child| child.is_named()));
            if !node.has_error() {
                for rule in syntax_rules {
                    let Some(check) = &rule.syntax else { continue };
                    if check.node_kind != node.kind() || rule.id == "tests.trivial-assertion" {
                        continue;
                    }
                    if unit.is_unconditional_entry_spelling(node.byte_range()) {
                        continue;
                    }
                    let Some(observation) = (check.observe)(node, &syntax) else {
                        continue;
                    };
                    let original = |range| {
                        unit.origin(range)
                            .filter(|origin| origin.expansion.is_none())
                            .and_then(|origin| origin.spelling)
                            .filter(|span| span.path.as_ref() == entry.path)
                    };
                    if rule.id == "simplify.redundant-return"
                        && original(observation.range.start..node.end_byte()).is_none()
                    {
                        // Recovery can drop a statement between the return and closing brace.
                        continue;
                    }
                    let Some(primary) =
                        original(observation.range).and_then(|span| locations.get(&span, None))
                    else {
                        continue;
                    };
                    let related = observation
                        .related
                        .into_iter()
                        .map(|range| original(range).and_then(|span| locations.get(&span, None)))
                        .collect::<Option<Vec<_>>>();
                    if let Some(related) = related {
                        result
                            .findings
                            .push(syntax_finding(settings, rule, primary, related, !recovered));
                    }
                }
            }
            continue;
        }
        let Some(span) = unit
            .origin(node.byte_range())
            .and_then(|origin| origin.spelling)
        else {
            continue;
        };
        let in_entry = span.path.as_ref() == entry.path;
        if !in_entry && !project.architecture {
            continue;
        }
        let Some(source) = unit.source(&span.path) else {
            continue;
        };
        if !suppression::may_be_directive(&source[span.bytes.clone()]) {
            continue;
        }
        let path = display_path(&span.path);
        let coordinates = locations
            .coordinates
            .entry(span.path)
            .or_insert_with(|| Coordinates::new(source));
        let parsed = suppression::parse(span.bytes, source, coordinates, &path, |id| {
            if in_entry {
                !syntax_enabled
                    || !unit.is_unconditional_entry_spelling(node.byte_range())
                    || id.is_none_or(|id| {
                        rules::get(id).is_some_and(|rule| rule.local.is_some())
                            || project::policy::is_project_rule(id)
                    })
            } else {
                id.is_some_and(|id| {
                    matches!(id, ARCHITECTURE | NEW_CYCLE) && settings.active.rules.contains_key(id)
                })
            }
        });
        if let Some(parsed) = parsed {
            if !in_entry
                && recovered
                && !parsed.as_ref().is_ok_and(|directive| {
                    include_lines
                        .get(&path)
                        .is_some_and(|lines| lines.contains(&(directive.range.start.line + 1)))
                })
            {
                continue;
            }
            if project.architecture
                && (!in_entry
                    || parsed.as_ref().is_ok_and(|directive| {
                        matches!(directive.rule_id, ARCHITECTURE | NEW_CYCLE)
                            && settings.active.rules.contains_key(directive.rule_id)
                    }))
            {
                result
                    .project
                    .as_mut()
                    .expect("architecture fragment")
                    .architecture_comments
                    .push(parsed);
            } else {
                match parsed {
                    Ok(directive) => result.suppressions.push(directive),
                    Err(error) => result.errors.push(error),
                }
            }
        }
    }
    true
}

struct Locations<'a> {
    unit: &'a TranslationUnit,
    coordinates: BTreeMap<Arc<Path>, Coordinates>,
}

impl Locations<'_> {
    fn get(&mut self, span: &SourceSpan, role: Option<&'static str>) -> Option<Location> {
        let text = self.unit.source(&span.path)?;
        let coordinates = self
            .coordinates
            .entry(Arc::clone(&span.path))
            .or_insert_with(|| Coordinates::new(text));
        Some(Location {
            path: display_path(&span.path),
            range: coordinates.range(span.bytes.clone()),
            role,
        })
    }

    fn origin(&mut self, origin: &Origin, role: &'static str, related: &mut Vec<Location>) {
        if let Some(span) = &origin.spelling {
            related.extend(self.get(span, Some(role)));
        }
        if let Some(expansion) = &origin.expansion {
            related.extend(self.get(&expansion.invocation, Some("macro_invocation")));
            if let Some(replacement) = &expansion.replacement {
                related.extend(self.get(replacement, Some("macro_replacement")));
            }
        }
    }
}

fn preprocess_reason(reason: CoverageReason) -> &'static str {
    match reason {
        CoverageReason::MissingEntry => "missing_preprocess_entry",
        CoverageReason::MissingInclude => "missing_include",
        CoverageReason::ModeledStandardHeader => "modeled_standard_header",
        CoverageReason::UnsupportedInclude => "unsupported_include",
        CoverageReason::ReadFailed => "include_read_failed",
        CoverageReason::InvalidUtf8 => "invalid_include_utf8",
        CoverageReason::UnsupportedSource => "unsupported_preprocess_source",
        CoverageReason::UnsupportedDirective => "unsupported_directive",
        CoverageReason::InvalidConditional => "invalid_conditional",
        CoverageReason::UnsupportedCondition => "unsupported_condition",
        CoverageReason::UnsupportedMacro => "unsupported_macro",
        CoverageReason::FileByteLimit => "preprocess_file_byte_limit",
        CoverageReason::InputByteLimit => "preprocess_input_byte_limit",
        CoverageReason::OutputByteLimit => "preprocess_output_byte_limit",
        CoverageReason::IncludeDepthLimit => "include_depth_limit",
        CoverageReason::FileVisitLimit => "include_file_visit_limit",
        CoverageReason::ExpansionLimit => "macro_expansion_limit",
    }
}
