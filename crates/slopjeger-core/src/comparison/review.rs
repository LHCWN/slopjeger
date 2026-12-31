use super::{coverage_gap, fingerprint, Audit, Key, Moves, Observation, Sources, State};
use crate::config::Settings;
use crate::diagnostic::{Finding, Location, Report, Suppression};
use crate::project::finding;
use crate::rules::{self, ASSERTION_REGRESSION, NEW_SUPPRESSION};
use crate::source::Coordinates;
use std::collections::{BTreeMap, BTreeSet};
use tree_sitter::Node;

struct Statement {
    identity: String,
    assertion: Option<rules::Assertion>,
    site: Location,
}

struct Test {
    site: Location,
    statements: Option<Vec<Statement>>,
}

fn tests(sources: &Sources, settings: &Settings) -> BTreeMap<String, Vec<Test>> {
    let mut tests = BTreeMap::<_, Vec<_>>::new();
    for (path, source) in &sources.files {
        let Some(native_path) = &source.selected_path else {
            continue;
        };
        let text = source.text();
        let configured = settings.gtest_paths.includes(native_path);
        if !rules::gtest_candidate(text, configured) {
            continue;
        }
        let Some(root) = source.root() else {
            continue;
        };
        let syntax = rules::gtest_context(root, text, configured);
        let Some(gtest_from) = syntax.gtest_from else {
            continue;
        };
        let coordinates = Coordinates::new(text);
        let location = |node: Node<'_>, role| Location {
            path: path.clone(),
            range: coordinates.range(node.byte_range()),
            role,
        };
        for test in rules::descendants(root).filter(|node| node.start_byte() >= gtest_from) {
            let Some(body) = rules::gtest_test(test, &syntax) else {
                continue;
            };
            let Some(declaration) = test.child_by_field_name("declarator") else {
                continue;
            };
            let conditional = std::iter::successors(test.parent(), Node::parent)
                .any(|ancestor| rules::is_conditional(ancestor.kind()));
            let statements = (!test.has_error()
                && !conditional
                && !rules::descendants(body).any(|node| node.kind().starts_with("preproc_")))
            .then(|| {
                rules::children(body)
                    .filter(|node| node.is_named() && !node.is_extra())
                    .map(|statement| {
                        let call = (statement.kind() == "expression_statement")
                            .then(|| statement.named_child(0))
                            .flatten();
                        let assertion = call.and_then(|call| rules::gtest_assertion(call, &syntax));
                        Statement {
                            identity: fingerprint(source.tokens(statement.byte_range())),
                            site: location(
                                call.filter(|_| assertion.is_some()).unwrap_or(statement),
                                None,
                            ),
                            assertion,
                        }
                    })
                    .collect()
            });
            tests
                .entry(source.anchor(declaration.byte_range()))
                .or_default()
                .push(Test {
                    site: location(declaration, None),
                    statements,
                });
        }
    }
    tests
}

pub(super) fn assertion_regressions(
    old: &Sources,
    new: &Sources,
    settings: &Settings,
    moves: &Moves<'_>,
    base_report: &Report,
    current_report: &Report,
) -> Vec<Finding> {
    let base = tests(old, settings);
    let current = tests(new, settings);
    let incomplete_search = [base_report, current_report].iter().any(|report| {
        report.coverage.scope == "selection"
            || report.coverage.skipped_files != 0
            || report
                .coverage
                .issues
                .iter()
                .any(|issue| issue.reason == "source_discovery_failed")
    });
    let mut findings = Vec::new();
    for (identity, tests) in &current {
        let ([test], Some([prior])) = (tests.as_slice(), base.get(identity).map(Vec::as_slice))
        else {
            continue;
        };
        if coverage_gap(base_report, &prior.site.path, ASSERTION_REGRESSION)
            || coverage_gap(current_report, &test.site.path, ASSERTION_REGRESSION)
        {
            continue;
        }
        let old_path = moves
            .old_for_new
            .get(test.site.path.as_str())
            .copied()
            .unwrap_or(&test.site.path);
        if old_path != prior.site.path {
            let new_path = moves
                .new_for_old
                .get(prior.site.path.as_str())
                .copied()
                .unwrap_or(&prior.site.path);
            if incomplete_search
                || coverage_gap(base_report, old_path, ASSERTION_REGRESSION)
                || coverage_gap(current_report, new_path, ASSERTION_REGRESSION)
            {
                continue;
            }
        }
        let (Some(before), Some(after)) = (&prior.statements, &test.statements) else {
            continue;
        };
        let mut changes = before
            .iter()
            .zip(after)
            .filter(|(old, new)| old.identity != new.identity);
        if let Some((old, new)) = changes.next() {
            if before.len() == after.len()
                && changes.next().is_none()
                && old
                    .assertion
                    .as_ref()
                    .is_some_and(|assertion| !assertion.passing)
                && new
                    .assertion
                    .as_ref()
                    .is_some_and(|assertion| assertion.literal_true)
            {
                findings.push(assertion_finding(
                    identity,
                    &new.site,
                    [old],
                    "A supported assertion was replaced with a literal true condition.",
                ));
                continue;
            }
        }
        // Require a pure deletion of direct modeled assertions. An added
        // helper call or a different assertion may preserve the test's check.
        let removed: Vec<_> = before
            .iter()
            .filter(|site| site.assertion.is_some())
            .collect();
        if removed.iter().any(|site| {
            site.assertion
                .as_ref()
                .is_some_and(|assertion| !assertion.passing)
        }) && before
            .iter()
            .filter(|site| site.assertion.is_none())
            .map(|site| &site.identity)
            .eq(after.iter().map(|site| &site.identity))
        {
            findings.push(assertion_finding(
                identity,
                &test.site,
                removed,
                "The test body lost all of its direct modeled assertions.",
            ));
        }
    }
    findings
}

fn assertion_finding<'a>(
    identity: &str,
    site: &Location,
    old: impl IntoIterator<Item = &'a Statement>,
    evidence: &str,
) -> Finding {
    let mut result = finding(
        ASSERTION_REGRESSION,
        site,
        identity,
        vec![evidence.to_owned()],
        Vec::new(),
        "medium",
    );
    result.base_locations = old
        .into_iter()
        .take(5)
        .map(|old| Location {
            role: Some("previous_assertion"),
            ..old.site.clone()
        })
        .collect();
    result
}

fn directive_key(directive: &Suppression, source: &super::sources::Source, path: &str) -> Key {
    let range = directive.range.start_byte..directive.range.end_byte;
    let target = source.next_line(range.end);
    Key {
        path: path.to_owned(),
        rule_id: NEW_SUPPRESSION,
        identity: Some(fingerprint([
            directive.rule_id.to_owned(),
            directive.reason.clone(),
            source.anchor(range),
            fingerprint(source.target_tokens(target)),
        ])),
    }
}

fn directive_site(directive: &Suppression, key: &Key) -> Observation {
    let location = Location {
        path: directive.path.clone(),
        range: directive.range.clone(),
        role: None,
    };
    let result = finding(
        NEW_SUPPRESSION,
        &location,
        key.identity.as_deref().unwrap_or_default(),
        vec![
            format!("Suppressed rule: {}.", directive.rule_id),
            format!("Reason: {}", directive.reason),
        ],
        Vec::new(),
        "medium",
    );
    Observation {
        finding: result,
        key: key.clone(),
        dependency: None,
        contexts: BTreeSet::new(),
        suppressed: false,
    }
}

pub(super) fn suppression_changes(
    base: &Report,
    current: &mut Report,
    old: &Sources,
    new: &Sources,
    moves: &Moves<'_>,
    audit: &mut Audit,
    visible: &mut Vec<Finding>,
) {
    // When only comments and whitespace changed, token order distinguishes
    // repeated statements without identifying them by physical line number.
    let current_paths: BTreeSet<_> = current
        .suppressions
        .iter()
        .map(|directive| directive.path.as_str())
        .collect();
    let aligned: BTreeSet<_> = current_paths
        .into_iter()
        .filter_map(|path| {
            let &old_path = moves.old_for_new.get(path)?;
            old.files
                .get(old_path)?
                .same_tokens(new.files.get(path)?)
                .then_some(old_path)
        })
        .collect();
    let position = |directive: &Suppression, source: &super::sources::Source, path: &str| {
        aligned
            .contains(path)
            .then(|| source.token_index(source.next_line(directive.range.end_byte).start))
            .flatten()
    };
    let mut previous = BTreeMap::<_, Vec<_>>::new();
    for directive in &base.suppressions {
        if let Some(source) = old.files.get(&directive.path) {
            previous
                .entry((
                    directive_key(directive, source, &directive.path),
                    position(directive, source, &directive.path),
                ))
                .or_default()
                .push(directive);
        }
    }
    let mut candidates = BTreeMap::<_, Vec<_>>::new();
    for directive in &current.suppressions {
        if let Some(source) = new.files.get(&directive.path) {
            let path = moves
                .old_for_new
                .get(directive.path.as_str())
                .copied()
                .unwrap_or(&directive.path);
            candidates
                .entry((
                    directive_key(directive, source, path),
                    position(directive, source, path),
                ))
                .or_default()
                .push(directive);
        }
    }
    let waivers: BTreeMap<_, _> = current
        .suppressions
        .iter()
        .enumerate()
        .filter(|(_, directive)| directive.rule_id == NEW_SUPPRESSION)
        .map(|(index, directive)| {
            (
                (directive.path.as_str(), directive.range.start.line + 1),
                index,
            )
        })
        .collect();
    let mut matches = BTreeMap::<_, Vec<_>>::new();
    for ((key, position), after) in candidates {
        let before = previous
            .get(&(key.clone(), position))
            .map_or(&[][..], Vec::as_slice);
        if after.len() <= before.len() {
            continue;
        }
        let current_sites = after
            .iter()
            .map(|directive| {
                let mut site = directive_site(directive, &key);
                if let Some(&index) =
                    waivers.get(&(directive.path.as_str(), directive.range.start.line))
                {
                    site.suppressed = true;
                    matches
                        .entry(index)
                        .or_default()
                        .push(site.finding.fingerprint.clone());
                }
                site
            })
            .collect();
        let prior_sites: Vec<_> = before
            .iter()
            .map(|directive| directive_site(directive, &key))
            .collect();
        let uncertain = !before.is_empty()
            || coverage_gap(base, &key.path, NEW_SUPPRESSION)
            || (!old.known.contains(&key.path) && base.coverage.scope == "selection")
            || after.iter().any(|site| {
                let path = site.path.as_str();
                moves.ambiguous_new.contains(path)
                    || (!base.coverage.complete && !moves.old_for_new.contains_key(path))
                    || site.status == "unverified"
            });
        audit.record(
            &key,
            if uncertain {
                State::Uncertain
            } else {
                State::Introduced
            },
            before.len(),
            &prior_sites,
            current_sites,
            visible,
        );
    }
    for (index, mut fingerprints) in matches {
        fingerprints.sort_unstable();
        let directive = &mut current.suppressions[index];
        directive.status = "matched";
        directive.matches = fingerprints;
    }
}
