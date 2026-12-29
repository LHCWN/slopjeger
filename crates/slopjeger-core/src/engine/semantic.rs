use super::{suppression, FileReport};
use crate::config::{digest, Settings};
use crate::diagnostic::{Finding, Location, ReportError};
use crate::frontend::lookup::{Lookup, Unresolved};
use crate::frontend::preprocess::{
    CoverageReason, Limits, Origin, Preprocessor, SourceSpan, TranslationUnit,
};
use crate::rules::{self, lossy_conversion};
use crate::source::{display_path, Coordinates, SourceEntry};
use std::collections::BTreeMap;
use std::path::Path;
use std::sync::Arc;

pub(super) fn analyze(
    preprocessor: &Preprocessor<'_>,
    entry: &SourceEntry,
    text: &str,
    settings: &Settings,
    result: &mut FileReport,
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
        Some(text),
    );
    let mut locations = Locations {
        unit: &unit,
        coordinates: BTreeMap::new(),
    };
    let lookup = match Lookup::new(&unit) {
        Ok(lookup) => lookup,
        Err(Unresolved::Preprocessing(reason)) => {
            let location = unit
                .coverage_gap()
                .and_then(|gap| locations.get(&gap.at, None));
            if reason == CoverageReason::ReadFailed {
                result.errors.push(ReportError {
                    code: "source_read_failed",
                    message: format!(
                        "could not read all preprocessing inputs for {}",
                        result.path
                    ),
                    location: location.clone(),
                });
            }
            result.issue(preprocess_reason(reason), location);
            return false;
        }
        Err(_) => {
            result.reasons.insert("parser_unavailable");
            return false;
        }
    };
    let root = lookup.tree().root_node();
    if root.has_error() {
        result.reasons.insert("parse_error");
    }
    let rule = rules::get(lossy_conversion::ID).expect("registered local rule");
    for observation in lossy_conversion::observe(&unit, &lookup, &settings.registry) {
        let primary = locations
            .get(&observation.primary, None)
            .expect("entry origin");
        match observation.outcome {
            Ok(loss) => {
                let related_locations = locations.related(&loss);
                let signature = &loss.call.declaration.signature;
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
                    confidence: "high",
                    blocking: settings.active.rules[rule.id].blocking,
                    path: primary.path,
                    range: primary.range,
                    message: rule.description,
                    evidence: vec![
                        format!(
                            "The selected overload {}({}) returns {}.",
                            signature.name,
                            signature.parameters.join(", "),
                            signature.result
                        ),
                        "The guard tests the failure state of the bound expected result."
                            .to_owned(),
                        format!("The enclosing function returns {}.", loss.outward_type),
                        loss.conversion,
                    ],
                    related_locations,
                    suggestion: rule.suggestion,
                    legitimate_if: rule.legitimate_if,
                    fingerprint: digest(identity.as_bytes()),
                });
            }
            Err(reason) => result.issue(reason, Some(primary)),
        }
    }

    // Collect active entry comments, using their physical lines in the
    // snapshot for the next-line suppression contract.
    let mut pending = vec![root];
    while let Some(node) = pending.pop() {
        if node.is_error() {
            continue;
        }
        if node.kind() == "comment" {
            if let Some(origin) = unit.origin(node.byte_range()) {
                if let Some(span) = origin
                    .spelling
                    .filter(|span| span.path.as_ref() == entry.path)
                {
                    let coordinates = locations
                        .coordinates
                        .entry(span.path)
                        .or_insert_with(|| Coordinates::new(text));
                    suppression::collect(span.bytes, text, coordinates, result, |id| {
                        !syntax_enabled || id.is_none_or(|id| id == rule.id)
                    });
                }
            }
        } else {
            pending.extend(rules::children(node).filter(|child| child.is_named()));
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

    fn related(&mut self, loss: &lossy_conversion::Loss) -> Vec<Location> {
        let mut related = Vec::new();
        related.extend(self.get(&loss.binding, Some("binding")));
        related.extend(self.get(&loss.guard, Some("failure_guard")));
        self.origin(&loss.call.origin, "call", &mut related);
        self.origin(
            &loss.call.declaration.origin,
            "selected_declaration",
            &mut related,
        );
        related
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
