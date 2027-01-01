use serde_json::{json, Value};
use slopjeger_core::comparison::{Group, State};
use slopjeger_core::config::Severity;
use slopjeger_core::diagnostic::{Finding, Location, Report, ReportError};
use slopjeger_core::rules;
use slopjeger_core::source::{external_header_location, SourceRange};
use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write as _;
use std::path::Path;

const SCHEMA: &str =
    "https://docs.oasis-open.org/sarif/sarif/v2.1.0/errata01/os/schemas/sarif-schema-2.1.0.json";
const ROOT_ID: &str = "%SRCROOT%";

pub(super) fn log(report: &Report, root: Option<&Path>) -> Value {
    let external_roots = report
        .active_config
        .as_ref()
        .map_or(&[][..], |config| config.external_include_paths());
    let mut ids = BTreeSet::new();
    if let Some(config) = &report.active_config {
        ids.extend(config.rule_ids());
    }
    ids.extend(report.findings.iter().map(|finding| finding.rule_id));
    let indices: BTreeMap<_, _> = ids
        .iter()
        .enumerate()
        .map(|(index, &id)| (id, index))
        .collect();
    let descriptors: Vec<_> = ids.into_iter().map(descriptor).collect();
    let revision = report
        .comparison
        .as_ref()
        .and_then(|audit| audit.base_revision.as_deref());
    let groups: BTreeMap<_, _> = report
        .comparison
        .iter()
        .flat_map(|audit| &audit.groups)
        .flat_map(|group| {
            group
                .current
                .iter()
                .map(move |site| (site.fingerprint.as_str(), group))
        })
        .collect();
    let results: Vec<_> = report
        .findings
        .iter()
        .map(|finding| {
            result(
                finding,
                indices[finding.rule_id],
                revision,
                groups.get(finding.fingerprint.as_str()).copied(),
                external_roots.len(),
            )
        })
        .collect();
    let notifications: Vec<_> = report
        .errors
        .iter()
        .map(|error| notification(error, None, external_roots.len()))
        .chain(
            report
                .comparison
                .iter()
                .flat_map(|audit| &audit.base_errors)
                .map(|error| notification(error, revision, external_roots.len())),
        )
        .collect();
    let mut invocation = json!({
        "executionSuccessful": report.summary.exit_code != 2,
        "exitCode": report.summary.exit_code,
    });
    if !notifications.is_empty() {
        invocation["toolExecutionNotifications"] = json!(notifications);
    }
    let mut log = json!({
        "$schema": SCHEMA,
        "version": "2.1.0",
        "runs": [{
            "tool": { "driver": {
                "name": "slopjeger",
                "fullName": "SlopJeger",
                "version": report.tool_version,
                "rules": descriptors
            } },
            "columnKind": "unicodeCodePoints",
            "defaultEncoding": "utf-8",
            "invocations": [invocation],
            "results": results,
            "properties": {
                "schema_version": report.schema_version,
                "mode": report.mode,
                "active_config": report.active_config,
                "config_digest": report.config_digest,
                "coverage": report.coverage,
                "suppressions": report.suppressions,
                "comparison": report.comparison,
                "summary": report.summary,
            },
        }],
    });
    let mut base_ids = serde_json::Map::new();
    if let Some(root) = root {
        base_ids.insert(ROOT_ID.into(), json!({ "uri": root_uri(root) }));
    }
    for (index, path) in external_roots.iter().enumerate() {
        base_ids.insert(
            external_base_id(index),
            json!({ "uri": root_uri(Path::new(path)) }),
        );
    }
    if !base_ids.is_empty() {
        log["runs"][0]["originalUriBaseIds"] = Value::Object(base_ids);
    }
    log
}

fn descriptor(id: &str) -> Value {
    let Some(rule) = rules::get(id) else {
        return json!({ "id": id });
    };
    json!({
        "id": rule.id,
        "shortDescription": { "text": rule.title },
        "fullDescription": { "text": rule.description },
        "help": { "text": rule.suggestion },
        "defaultConfiguration": { "level": level(rule.severity) },
        "properties": { "rule_version": rule.version, "gate_eligible": rule.gate_eligible },
    })
}

fn level(severity: Severity) -> &'static str {
    match severity {
        Severity::Info => "note",
        Severity::Warning => "warning",
        Severity::Error => "error",
    }
}

fn result(
    finding: &Finding,
    index: usize,
    revision: Option<&str>,
    group: Option<&Group>,
    external_count: usize,
) -> Value {
    let mut result = json!({
        "ruleId": finding.rule_id,
        "ruleIndex": index,
        "level": level(finding.severity),
        "message": { "text": finding.message },
        "locations": [physical(&finding.path, &finding.range, None, external_count)],
        "fingerprints": { "slopjegerRange/v1": finding.fingerprint },
        "properties": {
            "rule_version": finding.rule_version,
            "confidence": finding.confidence,
            "blocking": finding.blocking,
            "evidence": finding.evidence,
            "suggestion": finding.suggestion,
            "legitimate_if": finding.legitimate_if,
        },
    });
    let related: Vec<_> = finding
        .related_locations
        .iter()
        .map(|location| (location, None))
        .chain(
            finding
                .base_locations
                .iter()
                .map(|location| (location, revision)),
        )
        .enumerate()
        .map(|(index, (location, revision))| {
            let mut related = location_value(location, revision, external_count);
            related["id"] = json!(index + 1);
            related
        })
        .collect();
    if !related.is_empty() {
        result["relatedLocations"] = json!(related);
    }
    if let Some(group) = group {
        result["properties"]["comparison_state"] = json!(group.state);
        if let Some(identity) = &group.identity {
            result["partialFingerprints"] = json!({ "slopjegerComparison/v2": identity });
        }
        if group.state == State::Introduced {
            result["baselineState"] = json!("new");
        }
    }
    result
}

fn notification(error: &ReportError, revision: Option<&str>, external_count: usize) -> Value {
    let mut note = json!({
        "descriptor": { "id": error.code },
        "level": "error",
        "message": { "text": error.message },
    });
    if let Some(location) = &error.location {
        note["locations"] = json!([location_value(location, revision, external_count)]);
    }
    if let Some(revision) = revision {
        note["properties"] = json!({ "base_revision": revision });
    }
    note
}

fn location_value(location: &Location, revision: Option<&str>, external_count: usize) -> Value {
    let mut result = physical(&location.path, &location.range, revision, external_count);
    if let Some(role) = location.role {
        result["message"] = json!({ "text": role.replace('_', " ") });
    }
    result
}

fn external_base_id(index: usize) -> String {
    format!("%EXTERNAL_INCLUDE_{index}%")
}

fn physical(
    path: &str,
    range: &SourceRange,
    revision: Option<&str>,
    external_count: usize,
) -> Value {
    let artifact = if let Some((index, header)) =
        external_header_location(path).filter(|(index, _)| *index < external_count)
    {
        json!({ "uri": uri_path(header.as_bytes(), true), "uriBaseId": external_base_id(index) })
    } else {
        // Report paths already escape literal percent signs and raw path bytes.
        let encoded = uri_path(path.as_bytes(), true);
        match revision {
            Some(revision) => json!({ "uri": format!("git://base/{revision}/{encoded}") }),
            None => json!({ "uri": encoded, "uriBaseId": ROOT_ID }),
        }
    };
    let mut location = json!({
        "physicalLocation": {
            "artifactLocation": artifact,
            "region": {
                "startLine": range.start.line,
                "startColumn": range.start.column_without_bom(),
                "endLine": range.end.line,
                "endColumn": range.end.column_without_bom(),
                "byteOffset": range.start_byte,
                "byteLength": range.end_byte - range.start_byte,
            },
        },
    });
    if let Some(revision) = revision {
        location["properties"] = json!({ "base_revision": revision });
    }
    location
}

fn uri_path(path: &[u8], already_escaped: bool) -> String {
    let mut result = String::new();
    for (index, &byte) in path.iter().enumerate() {
        let escaped = already_escaped
            && byte == b'%'
            && path
                .get(index + 1..index + 3)
                .is_some_and(|hex| hex.iter().all(u8::is_ascii_hexdigit));
        if escaped || byte.is_ascii_alphanumeric() || b"-._~/".contains(&byte) {
            result.push(char::from(byte));
        } else {
            write!(result, "%{byte:02X}").expect("write to string");
        }
    }
    result
}

fn root_uri(root: &Path) -> String {
    #[cfg(windows)]
    let mut uri = windows_root_uri(&root.to_string_lossy());
    #[cfg(not(windows))]
    let mut uri = format!(
        "file://{}",
        uri_path(root.as_os_str().as_encoded_bytes(), false)
    );
    if !uri.ends_with('/') {
        uri.push('/');
    }
    uri
}

#[cfg(any(windows, test))]
fn windows_root_uri(root: &str) -> String {
    let path = root.replace('\\', "/");
    if let Some(network) = path.strip_prefix("//?/UNC/") {
        return format!("file://{}", uri_path(network.as_bytes(), false));
    }
    if let Some(drive) = path.strip_prefix("//?/") {
        return windows_disk_uri(drive);
    }
    if let Some(network) = path.strip_prefix("//") {
        return format!("file://{}", uri_path(network.as_bytes(), false));
    }
    windows_disk_uri(&path)
}

#[cfg(any(windows, test))]
fn windows_disk_uri(path: &str) -> String {
    if matches!(path.as_bytes(), [drive, b':', ..] if drive.is_ascii_alphabetic()) {
        format!(
            "file:///{}{}",
            &path[..2],
            uri_path(&path.as_bytes()[2..], false)
        )
    } else {
        format!("file:///{}", uri_path(path.as_bytes(), false))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_blocking_result_does_not_mean_the_invocation_failed() {
        let mut report = Report::default();
        report.summary.exit_code = 1;
        let sarif = log(&report, None);
        let invocation = &sarif["runs"][0]["invocations"][0];
        assert_eq!(invocation["exitCode"], 1);
        assert_eq!(invocation["executionSuccessful"], true);
    }

    #[test]
    fn windows_roots_use_file_uris_for_drives_and_network_shares() {
        assert_eq!(
            windows_root_uri(r"\\?\C:\scan root\100%"),
            "file:///C:/scan%20root/100%25"
        );
        assert_eq!(
            windows_root_uri(r"\\?\UNC\host\share\scan #root"),
            "file://host/share/scan%20%23root"
        );
    }
}
