use serde_json::Value;
use std::fs;
use std::io;
use std::path::Path;
use std::process::{Command, Output, Stdio};
use tempfile::TempDir;

const SOURCE: &str = include_str!("fixtures/branch-clone/main.cpp");
const SUPPRESSED: &str = include_str!("fixtures/branch-clone/suppressed.txt");

fn cli(root: &Path, args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_slopjeger"))
        .current_dir(root)
        .env_clear()
        .args(args)
        .output()
        .unwrap()
}

fn json(root: &Path, args: &[&str], exit: i32) -> Value {
    let output = cli(root, args);
    assert_eq!(
        output.status.code(),
        Some(exit),
        "{:?}\n{}",
        args,
        String::from_utf8_lossy(&output.stdout)
    );
    assert!(
        output.stderr.is_empty(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    serde_json::from_slice(&output.stdout).unwrap()
}

#[test]
fn standalone_branch_clone_demo_matches_reports() {
    let root = TempDir::new().unwrap();
    let source = root.path().join("main.cpp");
    let check = [
        "check",
        ".",
        "--only",
        "bug.branch-clone",
        "--format",
        "json",
    ];
    for (input, expected) in [
        (
            SOURCE.to_owned(),
            include_str!("fixtures/golden/advisory.json"),
        ),
        (
            SOURCE.replacen("return 1;", "return 2;", 1),
            include_str!("fixtures/golden/clean.json"),
        ),
        (
            SUPPRESSED.to_owned(),
            include_str!("fixtures/golden/suppressed.json"),
        ),
    ] {
        fs::write(&source, &input).unwrap();
        let output = cli(root.path(), &check);
        assert_eq!(
            output.status.code(),
            Some(0),
            "{}",
            String::from_utf8_lossy(&output.stderr)
        );
        assert_eq!(String::from_utf8(output.stdout).unwrap(), expected);
        assert_eq!(fs::read_to_string(&source).unwrap(), input);
    }
    let failure = cli(
        root.path(),
        &["check", ".", "--only", "bug.typo", "--format", "json"],
    );
    assert_eq!(failure.status.code(), Some(2));
    assert_eq!(
        String::from_utf8(failure.stdout).unwrap(),
        include_str!("fixtures/golden/failure.json")
    );
}

#[test]
fn coverage_partitions_and_parallel_results_are_stable() {
    let root = TempDir::new().unwrap();
    let dir = root.path();
    fs::create_dir(dir.join("dir with spaces")).unwrap();
    fs::create_dir(dir.join("generated")).unwrap();
    fs::write(
        dir.join("dir with spaces/é🦀.cpp"),
        SOURCE.replace('\n', "\r\n"),
    )
    .unwrap();
    fs::write(dir.join("invalid.cpp"), b"\x80").unwrap();
    fs::write(dir.join("too-large.hpp"), [b' '; 257]).unwrap();
    fs::write(dir.join("partial.cpp"), "#if FLAG\nvoid foo(){}\n#endif\n").unwrap();
    fs::write(dir.join("generated/skip.cpp"), SOURCE).unwrap();
    fs::write(dir.join("omit.CXX"), SOURCE).unwrap();
    fs::write(
        dir.join(".slopjegerignore"),
        "# project ignores\ngenerated/**\nomit.???\n",
    )
    .unwrap();
    let one = cli(
        dir,
        &[
            "check",
            "--max-file-bytes",
            "256",
            "--format=json",
            "--workers",
            "1",
        ],
    );
    let many = cli(
        dir,
        &[
            "check",
            "--max-file-bytes",
            "256",
            "--format=json",
            "--workers",
            "4",
        ],
    );
    assert!(one.status.success() && many.status.success());
    assert_eq!(one.stdout, many.stdout);
    let report: Value = serde_json::from_slice(&one.stdout).unwrap();
    let coverage = &report["coverage"];
    assert_eq!(coverage["eligible_files"], 4);
    assert_eq!(coverage["analyzed_files"], 1);
    assert_eq!(coverage["partial_files"], 1);
    assert_eq!(coverage["skipped_files"], 2);
    assert_eq!(coverage["excluded_files_or_directories"], 2);
    assert_eq!(
        coverage["stages"],
        serde_json::json!({"raw_parse": 2, "preprocessing": 0, "project_index": 0, "git": 0})
    );
    let bytes = ["analyzed_bytes", "partial_bytes", "skipped_bytes"]
        .iter()
        .map(|key| coverage[key].as_u64().unwrap())
        .sum::<u64>();
    assert_eq!(coverage["eligible_bytes"], bytes);
    assert_eq!(report["findings"][0]["path"], "dir with spaces/é🦀.cpp");
    assert_eq!(report["findings"][0]["range"]["start_byte"], 31);
    let strict = json(
        dir,
        &[
            "check",
            "--max-file-bytes",
            "256",
            "--strict-coverage",
            "--format",
            "json",
        ],
        2,
    );
    assert_eq!(strict["errors"][0]["code"], "strict_coverage");
}

#[test]
fn globs_use_source_names_with_literal_percent_signs() {
    let root = TempDir::new().unwrap();
    let dir = root.path();
    fs::create_dir(dir.join("tests")).unwrap();
    fs::write(
        dir.join("tests/a%b.cpp"),
        "TEST(Fixture, Case) { EXPECT_TRUE(true); }\n",
    )
    .unwrap();
    for pattern in ["tests/a%b.cpp", "tests/a?b.cpp"] {
        let config = format!("[scan]\nexclude = ['{pattern}']");
        fs::write(dir.join(".slopjeger.toml"), config).unwrap();
        let excluded = json(dir, &["check", "--format=json"], 0);
        assert_eq!(excluded["coverage"]["eligible_files"], 0, "{pattern}");
        assert_eq!(
            excluded["coverage"]["excluded"][0]["path"],
            "tests/a%25b.cpp"
        );

        let config = format!("[scan]\ngtest_paths = ['{pattern}']");
        fs::write(dir.join(".slopjeger.toml"), config).unwrap();
        let checked = json(
            dir,
            &["check", "--only=tests.trivial-assertion", "--format=json"],
            0,
        );
        assert_eq!(checked["summary"]["findings"], 1, "{pattern}");
        assert_eq!(checked["findings"][0]["path"], "tests/a%25b.cpp");
    }

    fs::write(dir.join("tests/🦀.cpp"), SOURCE).unwrap();
    fs::write(
        dir.join(".slopjeger.toml"),
        "[scan]\nexclude = ['tests/a%25b.cpp', 'tests/?.cpp']",
    )
    .unwrap();
    let report = json(dir, &["check", "--format=json"], 0);
    assert_eq!(report["coverage"]["eligible_files"], 1);
    assert_eq!(report["coverage"]["excluded"][0]["path"], "tests/🦀.cpp");
}

#[test]
fn closed_stdout_preserves_check_exit_status() {
    let root = TempDir::new().unwrap();
    fs::write(
        root.path().join("partial.cpp"),
        "#ifdef FLAG\nvoid f() {}\n#endif\n",
    )
    .unwrap();
    for (args, exit) in [
        (&["check", "--format=json"][..], 0),
        (&["check", "--format=json", "--only=bug.typo"][..], 2),
        (&["check", "--format=json", "--workers=0"][..], 2),
        (&["check", "--strict-coverage"][..], 2),
    ] {
        let (reader, writer) = io::pipe().unwrap();
        drop(reader);
        let output = Command::new(env!("CARGO_BIN_EXE_slopjeger"))
            .current_dir(root.path())
            .env_clear()
            .args(args)
            .stdout(Stdio::from(writer))
            .output()
            .unwrap();
        assert_eq!(output.status.code(), Some(exit), "{args:?}");
        assert!(!String::from_utf8_lossy(&output.stderr).contains("SlopJeger: "));
    }
}

#[test]
fn empty_projects_and_positional_scopes() {
    let root = TempDir::new().unwrap();
    let dir = root.path();
    let empty = json(dir, &["check", "--strict-coverage", "--format=json"], 0);
    assert_eq!(empty["coverage"]["empty_scope"], true);
    fs::create_dir(dir.join("selected")).unwrap();
    fs::write(dir.join("selected/in.cpp"), SOURCE).unwrap();
    fs::write(dir.join("out.cpp"), SOURCE).unwrap();
    let selected = json(
        dir,
        &["check", "selected", "selected/in.cpp", "--format=json"],
        0,
    );
    assert_eq!(selected["coverage"]["scope"], "selection");
    assert_eq!(selected["coverage"]["eligible_files"], 1);
    assert_eq!(selected["findings"][0]["path"], "selected/in.cpp");
    let from_outside = json(
        dir.join("selected").as_path(),
        &[
            "check",
            "--root",
            dir.to_str().unwrap(),
            dir.join("out.cpp").to_str().unwrap(),
            "--format=json",
        ],
        0,
    );
    assert_eq!(from_outside["findings"][0]["path"], "out.cpp");
    for path in ["missing.cpp", "../"] {
        let missing = json(dir, &["check", path, "--format=json"], 2);
        assert_eq!(missing["errors"][0]["code"], "invalid_selection");
    }
}

#[test]
fn default_profile_matches_implicit_selection() {
    let root = TempDir::new().unwrap();
    let dir = root.path();
    fs::write(
        dir.join("main.cpp"),
        "void f(bool b){if(b) g(); else g(); return;}",
    )
    .unwrap();
    let implicit = json(dir, &["check", "--format=json"], 0);
    assert_eq!(implicit["active_config"]["profile"], "default");
    assert_eq!(implicit["summary"]["findings"], 2);
    assert_eq!(implicit["coverage"]["stages"]["preprocessing"], 0);
    fs::write(dir.join(".slopjeger.toml"), "[lint]\nprofile = 'default'\n").unwrap();
    assert_eq!(json(dir, &["check", "--format=json"], 0), implicit);

    fs::write(dir.join(".slopjeger.toml"), "[lint]\nprofile = 'minimal'\n").unwrap();
    let explicit = json(dir, &["check", "--profile=default", "--format=json"], 0);
    assert_eq!(explicit, implicit);
}

#[test]
fn flag_and_policy_validation() {
    let root = TempDir::new().unwrap();
    let dir = root.path();
    fs::write(
        dir.join("main.cpp"),
        "void f(bool b){if(b) g(); else g(); return;}",
    )
    .unwrap();
    fs::write(
        dir.join(".slopjeger.toml"),
        r#"
[lint]
profile = "minimal"
[rules."bug.branch-clone"]
enabled = false
blocking = true
"#,
    )
    .unwrap();
    let minimal = json(dir, &["check", "--format=json"], 0);
    assert!(minimal["findings"].as_array().unwrap().is_empty());
    let strict = json(dir, &["check", "--profile=strict", "--format=json"], 0);
    assert_eq!(
        strict["findings"][0]["rule_id"],
        "simplify.redundant-return"
    );
    let only = json(
        dir,
        &[
            "check",
            "--only=bug.branch-clone",
            "--fail-on=info",
            "--format=json",
        ],
        0,
    );
    assert_eq!(only["findings"][0]["rule_id"], "bug.branch-clone");
    assert_eq!(only["findings"][0]["blocking"], false);
    let clap_error = json(dir, &["check", "--format=json", "--workers=0"], 2);
    assert_eq!(clap_error["errors"][0]["code"], "invalid_request");
    for setting in [
        "[scan]\nmax_file_bytes = 0",
        "[scan]\nexclude = ['f[']",
        "[scan]\nunknown = true",
        "[rules.'typo']\nenabled = false",
    ] {
        fs::write(dir.join(".slopjeger.toml"), setting).unwrap();
        let invalid = json(dir, &["check", "--format=json"], 2);
        assert_eq!(invalid["errors"][0]["code"], "invalid_configuration");
        assert_eq!(invalid["coverage"]["stages"]["raw_parse"], 0);
    }
}

#[test]
fn suppressions_are_audited_only_in_supported_source() {
    let root = TempDir::new().unwrap();
    let dir = root.path();
    let source = dir.join("test.cpp");
    let check = ["check", "--only=bug.branch-clone", "--format=json"];
    let line = "// slopjeger-ignore-next-line[bug.branch-clone]: needed";
    fs::write(
        &source,
        format!("void f() {{\r\n{line}\r\nif(b) g(); else g();\r\n}}"),
    )
    .unwrap();
    let matched = json(dir, &check, 0);
    assert_eq!(matched["suppressions"][0]["status"], "matched");
    assert_eq!(
        matched["suppressions"][0]["range"]["end"]["column"],
        line.chars().count() + 1
    );
    fs::write(
        &source,
        format!("void f() {{\n{line}\n\nif(b) g(); else g();\n}}"),
    )
    .unwrap();
    let stale = json(dir, &check, 0);
    assert_eq!(stale["suppressions"][0]["status"], "stale");
    assert_eq!(stale["summary"]["findings"], 1);
    fs::write(&source, format!("#if 0\n{line}\n#endif\nvoid f(){{ const auto s = R\"({line})\"; if(b) g(); else g(); }}")).unwrap();
    let ignored = json(dir, &check, 0);
    assert_eq!(ignored["suppressions"], serde_json::json!([]));
    assert_eq!(ignored["summary"]["findings"], 1);
    for content in [
        "void f() { // slopjeger-ignore-next-line[bug.branch-clone]: after code\nif(b) g(); else g();\n}",
        "// slopjeger-ignore-next-line[bug.blah]: unknown\n",
        "// slopjeger-ignore-next-line[bug.branch-clone]:  \n",
    ] {
        fs::write(&source, content).unwrap();
        let invalid = json(dir, &check, 2);
        assert_eq!(invalid["errors"][0]["code"], "invalid_suppression");
        assert_eq!(invalid["coverage"]["complete"], false);
    }
}

#[test]
fn block_suppression_reason_can_end_in_a_backslash() {
    let root = TempDir::new().unwrap();
    fs::write(
        root.path().join("main.cpp"),
        "void f() {\n/* slopjeger-ignore-next-line[bug.branch-clone]: Path ends in \\ */\nif(b) g(); else g();\n}\n",
    )
    .unwrap();
    let report = json(
        root.path(),
        &["check", "--only=bug.branch-clone", "--format=json"],
        0,
    );
    assert_eq!(report["summary"]["findings"], 0);
    assert_eq!(report["suppressions"][0]["status"], "matched");
    assert_eq!(report["suppressions"][0]["reason"], "Path ends in \\");
}

#[test]
fn rules_and_explain_use_the_same_catalog() {
    let root = TempDir::new().unwrap();
    let cmd = cli(root.path(), &["rules"]);
    assert!(cmd.status.success());
    let list = String::from_utf8(cmd.stdout).unwrap();
    assert_eq!(list.lines().count(), 18);
    let ids: Vec<_> = list
        .lines()
        .map(|line| line.split_once('\t').unwrap().0)
        .collect();
    assert!(ids.windows(2).all(|pair| pair[0] < pair[1]));
    assert!(ids.contains(&"design.duplicate-body"));
    assert!(ids.contains(&"architecture.new-component-cycle"));
    assert!(ids.contains(&"design.duplicate-new-helper"));
    assert!(ids.contains(&"errors.strategy-drift"));
    assert!(ids.contains(&"tests.assertion-regression"));
    assert!(ids.contains(&"review.new-suppression"));
    assert!(ids.contains(&"errors.placeholder-success"));
    for id in ids {
        let detail = cli(root.path(), &["explain", id]);
        assert!(detail.status.success());
        assert!(String::from_utf8(detail.stdout).unwrap().starts_with(id));
    }
    let unknown = cli(root.path(), &["explain", "typo"]);
    assert_eq!(unknown.status.code(), Some(2));
}

#[cfg(unix)]
#[test]
fn symlink_loops_and_escaped_paths() {
    use std::ffi::OsStr;
    use std::os::unix::ffi::OsStrExt;
    use std::os::unix::fs::symlink;
    let root = TempDir::new().unwrap();
    let outside = TempDir::new().unwrap();
    let dir = root.path();
    fs::write(outside.path().join("outside.cpp"), SOURCE).unwrap();
    symlink(outside.path(), dir.join("other")).unwrap();
    symlink(".", dir.join("loop")).unwrap();
    symlink(outside.path().join("outside.cpp"), dir.join("link.cpp")).unwrap();
    fs::write(dir.join(OsStr::from_bytes(b"a\xff.cpp")), SOURCE).unwrap();
    fs::write(dir.join("a%FF.cpp"), SOURCE).unwrap();
    let report = json(dir, &["check", "--format=json"], 0);
    assert_eq!(report["coverage"]["eligible_files"], 2);
    assert_eq!(report["coverage"]["excluded_files_or_directories"], 3);
    assert_eq!(report["findings"][0]["path"], "a%25FF.cpp");
    assert_eq!(report["findings"][1]["path"], "a%FF.cpp");
    let selected_link = json(dir, &["check", "other/outside.cpp", "--format=json"], 2);
    assert_eq!(selected_link["errors"][0]["code"], "invalid_selection");
    let absolute_link = dir.join("loop/link.cpp");
    let selected_link = json(
        dir,
        &["check", absolute_link.to_str().unwrap(), "--format=json"],
        2,
    );
    assert_eq!(selected_link["errors"][0]["code"], "invalid_selection");
    symlink(
        outside.path().join("outside.cpp"),
        dir.join(".slopjeger.toml"),
    )
    .unwrap();
    let policy = json(dir, &["check", "--format=json"], 2);
    assert_eq!(policy["errors"][0]["code"], "policy_read_failed");
}

const LOSSY_SOURCE: &str = include_str!("fixtures/lossy-conversion/main.cpp");
const LOSSY_HEADER: &str = include_str!("fixtures/lossy-conversion/include/api.hpp");
const LOSSY_CONFIG: &str = include_str!("fixtures/lossy-conversion/.slopjeger.toml");
const LOSSY_CHECK: &[&str] = &[
    "check",
    "main.cpp",
    "--only=errors.lossy-conversion",
    "--format=json",
];

fn lossy_fixture(dir: &Path, source: &str, header: &str, config: &str) {
    fs::create_dir_all(dir.join("include")).unwrap();
    fs::write(dir.join("main.cpp"), source).unwrap();
    fs::write(dir.join("include/api.hpp"), header).unwrap();
    fs::write(dir.join(".slopjeger.toml"), config).unwrap();
}

fn original_bytes<'a>(location: &Value, source: &'a str, path: &str) -> &'a str {
    assert_eq!(location["path"], path);
    let range = &location["range"];
    &source[range["start_byte"].as_u64().unwrap() as usize
        ..range["end_byte"].as_u64().unwrap() as usize]
}

#[test]
fn lossy_conversion_distinguishes_failure_absence_and_uncertainty() {
    let root = TempDir::new().unwrap();
    let dir = root.path();
    lossy_fixture(dir, LOSSY_SOURCE, LOSSY_HEADER, LOSSY_CONFIG);
    let report = json(dir, LOSSY_CHECK, 0);
    assert_eq!(
        cli(dir, LOSSY_CHECK).stdout,
        include_bytes!("fixtures/golden/lossy-conversion.json")
    );
    assert_eq!(report["coverage"]["complete"], true);
    assert_eq!(report["coverage"]["eligible_files"], 1);
    assert_eq!(report["coverage"]["stages"]["raw_parse"], 0);
    assert_eq!(report["coverage"]["stages"]["preprocessing"], 1);
    assert_eq!(report["summary"]["findings"], 1);
    let finding = &report["findings"][0];
    assert_eq!(finding["rule_id"], "errors.lossy-conversion");
    assert_eq!(finding["confidence"], "high");
    assert_eq!(finding["blocking"], false);
    assert_eq!(
        original_bytes(finding, LOSSY_SOURCE, "main.cpp"),
        "return std::nullopt;"
    );
    assert_eq!(
        finding["range"]["start"],
        serde_json::json!({"line": 7, "column": 9})
    );
    let related = finding["related_locations"].as_array().unwrap();
    for (role, text, path, expected) in [
        ("binding", LOSSY_SOURCE, "main.cpp", "result"),
        ("failure_guard", LOSSY_SOURCE, "main.cpp", "(!result)"),
        ("macro_invocation", LOSSY_SOURCE, "main.cpp", "OPEN(path)"),
        (
            "macro_replacement",
            LOSSY_HEADER,
            "include/api.hpp",
            "io::open(x)",
        ),
        (
            "selected_declaration",
            LOSSY_HEADER,
            "include/api.hpp",
            "std::expected<Value, Error> open(Path const&, int = 0);",
        ),
    ] {
        let site = related.iter().find(|site| site["role"] == role).unwrap();
        assert_eq!(original_bytes(site, text, path), expected);
    }
    assert_eq!(
        finding["evidence"][0],
        "The selected overload io::open(Path const&, int) returns std::expected<Value, Error>."
    );

    // Change only the selected declaration, keeping the source and context fixed.
    let optional = LOSSY_HEADER.replacen(
        "std::expected<Value, Error> open",
        "std::optional<Value> open",
        1,
    );
    fs::write(dir.join("include/api.hpp"), optional).unwrap();
    let clean = json(dir, LOSSY_CHECK, 0);
    assert_eq!(clean["findings"], serde_json::json!([]));
    assert_eq!(clean["coverage"]["complete"], true);

    let missing = LOSSY_HEADER.replace(
        "std::expected<Value, Error> open(Path const&, int = 0);",
        "",
    );
    fs::write(dir.join("include/api.hpp"), missing).unwrap();
    let uncertain = json(dir, LOSSY_CHECK, 0);
    assert_eq!(
        cli(dir, LOSSY_CHECK).stdout,
        include_bytes!("fixtures/golden/lossy-conversion-unresolved.json")
    );
    assert_eq!(uncertain["findings"], serde_json::json!([]));
    assert_eq!(uncertain["coverage"]["partial_files"], 1);
    let issue = &uncertain["coverage"]["issues"][0];
    assert_eq!(issue["reason"], "no_call_candidate");
    assert_eq!(
        original_bytes(&issue["location"], LOSSY_SOURCE, "main.cpp"),
        "return std::nullopt;"
    );
    let mut strict = LOSSY_CHECK.to_vec();
    strict.push("--strict-coverage");
    assert_eq!(
        json(dir, &strict, 2)["errors"][0]["code"],
        "strict_coverage"
    );
    assert_eq!(
        fs::read_to_string(dir.join("main.cpp")).unwrap(),
        LOSSY_SOURCE
    );
}

#[test]
fn lossy_conversion_preserves_local_and_configuration_boundaries() {
    let root = TempDir::new().unwrap();
    let dir = root.path();
    for (source, header, findings, reason) in [
        (
            LOSSY_SOURCE.replace("OPEN(path)", "io::open(path)"),
            LOSSY_HEADER.to_owned(),
            1,
            None,
        ),
        (
            LOSSY_SOURCE
                .replace("!result", "!result.has_value()")
                .replace("std::nullopt", "{}"),
            LOSSY_HEADER.to_owned(),
            1,
            None,
        ),
        (
            LOSSY_SOURCE
                .replace("auto result", "const auto result")
                .replace("std::nullopt", "::std::nullopt"),
            LOSSY_HEADER.to_owned(),
            1,
            None,
        ),
        (
            LOSSY_SOURCE.to_owned() + "\nvoid broken() { int n = ; }\n",
            LOSSY_HEADER.to_owned(),
            1,
            Some("parse_error"),
        ),
        (
            "void broken() { int n = ; }\n".to_owned() + LOSSY_SOURCE,
            LOSSY_HEADER.to_owned(),
            1,
            Some("parse_error"),
        ),
        (
            LOSSY_SOURCE.replace("if (!result)", "if (result)"),
            LOSSY_HEADER.to_owned(),
            0,
            None,
        ),
        (
            LOSSY_SOURCE.replace("return std::nullopt;", "return Value{};"),
            LOSSY_HEADER.to_owned(),
            0,
            None,
        ),
        (
            LOSSY_SOURCE.replace(
                "return std::nullopt;",
                "{ auto fallback = []() -> std::optional<Value> { return std::nullopt; }; }",
            ),
            LOSSY_HEADER.to_owned(),
            0,
            None,
        ),
        (
            LOSSY_SOURCE.replace("if (!result)", "if (!result.has_value() && true)"),
            LOSSY_HEADER.to_owned(),
            0,
            None,
        ),
        (
            LOSSY_SOURCE.replace("if (!result)", "mutate(result);\n    if (!result)"),
            LOSSY_HEADER.to_owned(),
            0,
            Some("unsupported_local_flow"),
        ),
        (
            LOSSY_SOURCE.to_owned(),
            LOSSY_HEADER.replace("int open(char const*);", "int open(Path const&);"),
            0,
            Some("unresolved_overload"),
        ),
        (
            LOSSY_SOURCE.replace(
                "auto result",
                "enum class std { nullopt };\n    auto result",
            ),
            LOSSY_HEADER.to_owned(),
            0,
            Some("unresolved_return_contract"),
        ),
        (
            LOSSY_SOURCE.to_owned(),
            LOSSY_HEADER.to_owned() + "\nbool operator!(const std::expected<Value, Error>&);\n",
            0,
            Some("unsupported_failure_guard"),
        ),
        (
            LOSSY_SOURCE.replace(
                "std::optional<Value> load",
                "using Alias = std::optional<Value>;\nAlias load",
            ),
            LOSSY_HEADER.to_owned(),
            0,
            Some("unresolved_return_contract"),
        ),
    ] {
        lossy_fixture(dir, &source, &header, LOSSY_CONFIG);
        let report = json(dir, LOSSY_CHECK, 0);
        assert_eq!(
            report["summary"]["findings"], findings,
            "{source}\n{report}"
        );
        assert_eq!(
            report["coverage"]["issues"][0]["reason"].as_str(),
            reason,
            "{source}\n{report}"
        );
    }

    lossy_fixture(
        dir,
        LOSSY_SOURCE,
        LOSSY_HEADER,
        &LOSSY_CONFIG.replace("FEATURE=1", "FEATURE=0"),
    );
    let optional = json(dir, LOSSY_CHECK, 0);
    assert_eq!(optional["summary"]["findings"], 0);
    assert_eq!(optional["coverage"]["complete"], true);
    fs::remove_file(dir.join("include/api.hpp")).unwrap();
    let missing = json(dir, LOSSY_CHECK, 0);
    let issue = &missing["coverage"]["issues"][0];
    assert_eq!(issue["reason"], "missing_include");
    assert_eq!(
        original_bytes(&issue["location"], LOSSY_SOURCE, "main.cpp"),
        "<api.hpp>"
    );

    let excluded = format!("[scan]\nexclude = ['include/**']\n{LOSSY_CONFIG}");
    lossy_fixture(dir, LOSSY_SOURCE, LOSSY_HEADER, &excluded);
    assert_eq!(
        json(dir, LOSSY_CHECK, 0)["coverage"]["issues"][0]["reason"],
        "missing_include"
    );
    lossy_fixture(
        dir,
        LOSSY_SOURCE,
        LOSSY_HEADER,
        &format!("[scan]\nmax_file_bytes = 400\n{LOSSY_CONFIG}"),
    );
    assert_eq!(
        json(dir, LOSSY_CHECK, 0)["coverage"]["issues"][0]["reason"],
        "preprocess_file_byte_limit"
    );
}

#[test]
fn lossy_conversion_checks_negation_visibility_and_adl() {
    let root = TempDir::new().unwrap();
    let dir = root.path();
    let mut strict = LOSSY_CHECK.to_vec();
    strict.push("--strict-coverage");
    let unrelated = "\nnamespace unrelated { struct Flag {}; bool operator!(Flag); }\n";
    let late_global = "\nbool operator!(const std::expected<Value, Error>&);\n";
    for (source, header) in [
        (LOSSY_SOURCE.to_owned() + unrelated, LOSSY_HEADER.to_owned()),
        (LOSSY_SOURCE.to_owned(), LOSSY_HEADER.to_owned() + unrelated),
        (
            LOSSY_SOURCE.to_owned() + late_global,
            LOSSY_HEADER.to_owned(),
        ),
    ] {
        lossy_fixture(dir, &source, &header, LOSSY_CONFIG);
        let report = json(dir, &strict, 0);
        assert_eq!(report["summary"]["findings"], 1, "{report}");
        assert_eq!(report["coverage"]["complete"], true);
    }

    let associated = LOSSY_HEADER
        .replace("struct Error {};", "namespace detail { struct Error {}; bool operator!(const std::expected<Value, Error>&); }")
        .replace("expected<Value, Error> open", "expected<Value, detail::Error> open");
    for (source, header) in [
        (LOSSY_SOURCE.to_owned(), associated),
        (
            LOSSY_SOURCE.to_owned(),
            LOSSY_HEADER.to_owned() + late_global,
        ),
        (
            LOSSY_SOURCE.to_owned(),
            LOSSY_HEADER.to_owned() + &late_global.replace("operator!", "(operator!)"),
        ),
        (
            LOSSY_SOURCE.replace(
                "    auto result",
                "    bool operator!(const std::expected<Value, Error>&);\n    auto result",
            ),
            LOSSY_HEADER.to_owned(),
        ),
    ] {
        lossy_fixture(dir, &source, &header, LOSSY_CONFIG);
        let report = json(dir, &strict, 2);
        assert_eq!(report["summary"]["findings"], 0);
        assert_eq!(
            report["coverage"]["issues"][0]["reason"],
            "unsupported_failure_guard"
        );
    }
}

#[test]
fn lossy_conversion_uses_exact_configured_status_and_active_suppressions() {
    let root = TempDir::new().unwrap();
    let dir = root.path();
    let status = LOSSY_SOURCE
        .replace("std::optional<Value> load", "int load")
        .replace("std::nullopt", "-1")
        .replace("*result", "0");
    let model = format!(
        r#"{LOSSY_CONFIG}
[[models.functions]]
name = "load"
parameter_types = ["const Path &"]
result_type = "int"
contract = "status"
success = 0
"#
    );
    lossy_fixture(dir, &status, LOSSY_HEADER, &model);
    let report = json(dir, LOSSY_CHECK, 0);
    assert_eq!(report["summary"]["findings"], 1, "{report}");
    assert_eq!(
        report["findings"][0]["evidence"][3],
        "The return emits a generic failure status (-1) under the configured success value 0."
    );
    assert_eq!(
        report["active_config"]["models"]["functions"][0]["success"],
        0
    );
    for spelling in ["- 1", "-/**/1"] {
        let source = status.replace("return -1;", &format!("return {spelling};"));
        lossy_fixture(dir, &source, LOSSY_HEADER, &model);
        let report = json(dir, LOSSY_CHECK, 0);
        assert_eq!(report["summary"]["findings"], 1);
        assert_eq!(
            original_bytes(&report["findings"][0], &source, "main.cpp"),
            format!("return {spelling};")
        );
    }
    let mut strict = LOSSY_CHECK.to_vec();
    strict.push("--strict-coverage");
    let source = status.replace("return -1;", "return STATUS;");
    for (value, exit) in [(0, 0), (1, 2)] {
        let source = format!("#define STATUS {value}\n{source}");
        lossy_fixture(dir, &source, LOSSY_HEADER, &model);
        let report = json(dir, &strict, exit);
        assert_eq!(report["summary"]["findings"], 0);
        assert_eq!(report["coverage"]["complete"], value == 0);
        if value != 0 {
            let issue = &report["coverage"]["issues"][0];
            assert_eq!(issue["reason"], "unmapped_semantic_origin");
            assert_eq!(
                original_bytes(&issue["location"], &source, "main.cpp"),
                "return"
            );
        }
    }
    let wrong_signature = model.replace("const Path &", "Path");
    lossy_fixture(dir, &status, LOSSY_HEADER, &wrong_signature);
    let unknown = json(dir, LOSSY_CHECK, 0);
    assert_eq!(unknown["summary"]["findings"], 0);
    assert_eq!(
        unknown["coverage"]["issues"][0]["reason"],
        "unresolved_return_contract"
    );
    lossy_fixture(
        dir,
        &status,
        LOSSY_HEADER,
        &model.replace("success = 0", "success = -1"),
    );
    assert_eq!(json(dir, LOSSY_CHECK, 0)["summary"]["findings"], 0);
    let bool_model = model
        .replace("int", "bool")
        .replace("success = 0", "success = 1");
    let bool_status = status
        .replace("int load", "bool load")
        .replace("return -1;", "return false;")
        .replace("return 0;", "return true;");
    lossy_fixture(dir, &bool_status, LOSSY_HEADER, &bool_model);
    assert_eq!(json(dir, LOSSY_CHECK, 0)["summary"]["findings"], 1);
    lossy_fixture(
        dir,
        &bool_status,
        LOSSY_HEADER,
        &bool_model.replace("success = 1", "success = 2"),
    );
    assert_eq!(
        json(dir, LOSSY_CHECK, 2)["errors"][0]["code"],
        "invalid_configuration"
    );

    let directive = "// slopjeger-ignore-next-line[errors.lossy-conversion]: intentional adapter";
    for (branch, count) in [(0, 1), (1, 0)] {
        let source = LOSSY_SOURCE.replace(
            "        return std::nullopt;",
            &format!("#if {branch}\n        {directive}\n        return std::nullopt;\n#else\n        return std::nullopt;\n#endif"),
        );
        lossy_fixture(dir, &source, LOSSY_HEADER, LOSSY_CONFIG);
        let report = json(dir, LOSSY_CHECK, 0);
        assert_eq!(report["summary"]["findings"], count);
        assert_eq!(report["summary"]["suppressed_findings"], 1 - count);
    }

    let source = LOSSY_SOURCE
        .replace(
            "        return std::nullopt;",
            &format!("        {directive}\n        return std::nullopt;"),
        )
        .replace('\n', "\r\n");
    let mixed = [
        "check",
        "main.cpp",
        "--only=bug.branch-clone,errors.lossy-conversion",
        "--format=json",
    ];
    lossy_fixture(
        dir,
        &source,
        &LOSSY_HEADER.replace('\n', "\r\n"),
        LOSSY_CONFIG,
    );
    let report = json(dir, &mixed, 0);
    assert_eq!(report["coverage"]["stages"]["raw_parse"], 1);
    assert_eq!(report["coverage"]["stages"]["preprocessing"], 1);
    assert_eq!(report["suppressions"].as_array().unwrap().len(), 1);
    assert_eq!(report["suppressions"][0]["status"], "matched");
    assert_eq!(
        original_bytes(&report["suppressions"][0], &source, "main.cpp"),
        directive
    );
}

#[test]
fn semantic_scans_are_demand_driven_and_deterministic() {
    let root = TempDir::new().unwrap();
    let dir = root.path();
    lossy_fixture(dir, LOSSY_SOURCE, LOSSY_HEADER, LOSSY_CONFIG);
    fs::write(
        dir.join("another.cpp"),
        LOSSY_SOURCE.replace(" load(", " other_load("),
    )
    .unwrap();
    let base = ["check", "--format=json", "--only=errors.lossy-conversion"];
    let serial = cli(dir, &base);
    let parallel = cli(dir, &[&base[..], &["--workers=4"]].concat());
    assert!(serial.status.success() && parallel.status.success());
    assert_eq!(serial.stdout, parallel.stdout);
    let report: Value = serde_json::from_slice(&serial.stdout).unwrap();
    assert_eq!(report["summary"]["findings"], 2);
    assert_eq!(report["coverage"]["stages"]["preprocessing"], 3);
    let preview = json(dir, &["check", "--format=json"], 0);
    assert_eq!(preview["coverage"]["stages"]["preprocessing"], 0);
    assert_eq!(preview["summary"]["findings"], 0);
}

#[cfg(unix)]
#[test]
fn targeted_semantic_scans_only_probe_relevant_include_paths() {
    use std::os::unix::fs::PermissionsExt;

    let root = TempDir::new().unwrap();
    let dir = root.path();
    let config = LOSSY_CONFIG.replace("[\"include\"]", "[\"unreadable\", \"include\"]");
    let main = LOSSY_SOURCE.replace("<api.hpp>", "\"include/api.hpp\"");
    lossy_fixture(dir, &main, LOSSY_HEADER, &config);
    let unavailable = dir.join("unreadable");
    fs::create_dir(&unavailable).unwrap();
    fs::write(unavailable.join("api.hpp"), LOSSY_HEADER).unwrap();
    fs::write(
        dir.join("another.cpp"),
        format!(
            "{LOSSY_SOURCE}\nvoid clone(bool b) {{ if (b) {{ work(); }} else {{ work(); }} }}\n"
        ),
    )
    .unwrap();

    let permissions = fs::metadata(&unavailable).unwrap().permissions();
    fs::set_permissions(&unavailable, fs::Permissions::from_mode(0o000)).unwrap();
    let denied = fs::metadata(unavailable.join("api.hpp"))
        .is_err_and(|error| error.kind() == io::ErrorKind::PermissionDenied);
    let selected = cli(dir, &[LOSSY_CHECK, &["--strict-coverage"]].concat());
    let mixed = cli(
        dir,
        &[
            "check",
            "main.cpp",
            "another.cpp",
            "--only=bug.branch-clone,errors.lossy-conversion",
            "--format=json",
        ],
    );
    fs::set_permissions(&unavailable, permissions).unwrap();

    assert!(
        selected.status.success(),
        "{}",
        String::from_utf8_lossy(&selected.stdout)
    );
    let report: Value = serde_json::from_slice(&selected.stdout).unwrap();
    assert_eq!(report["coverage"]["eligible_files"], 1);
    assert_eq!(report["summary"]["findings"], 1);
    if denied {
        assert_eq!(mixed.status.code(), Some(2));
        let report: Value = serde_json::from_slice(&mixed.stdout).unwrap();
        assert_eq!(report["findings"][0]["rule_id"], "bug.branch-clone");
        assert_eq!(report["findings"][0]["path"], "another.cpp");
        assert_eq!(report["findings"][1]["rule_id"], "errors.lossy-conversion");
        assert_eq!(report["findings"][1]["path"], "main.cpp");
        assert_eq!(report["coverage"]["partial_files"], 1);
        let issue = &report["coverage"]["issues"][0];
        assert_eq!(issue["reason"], "include_read_failed");
        assert_eq!(
            original_bytes(&issue["location"], LOSSY_SOURCE, "another.cpp"),
            "<api.hpp>"
        );
        assert_eq!(report["errors"][0]["code"], "source_read_failed");
    }
}

#[test]
fn lossy_conversion_reuses_local_scope_for_repeated_candidates() {
    use std::fmt::Write as _;

    let root = TempDir::new().unwrap();
    let dir = root.path();
    let mut source =
        "#include <api.hpp>\nstd::optional<Value> load(Path const& path) {\n".to_owned();
    let candidates = 1000;
    for index in 0..candidates {
        writeln!(
            source,
            "    auto result{index} = OPEN(path);\n    if (!result{index}) return std::nullopt;"
        )
        .unwrap();
    }
    source.push_str("    return {};\n}\n");
    lossy_fixture(dir, &source, LOSSY_HEADER, LOSSY_CONFIG);
    let report = json(dir, LOSSY_CHECK, 0);
    assert_eq!(report["summary"]["findings"], candidates);
    assert_eq!(report["coverage"]["complete"], true);
    let findings = report["findings"].as_array().unwrap();
    assert_eq!(
        original_bytes(
            &findings[candidates - 1]["related_locations"][0],
            &source,
            "main.cpp"
        ),
        "result999"
    );
}

const M1C_RULES: &str = concat!(
    "bug.branch-clone,bug.empty-catch,bug.chained-comparison,simplify.redundant-return,",
    "tests.trivial-assertion,errors.lossy-conversion,errors.failure-as-success,",
    "errors.mixed-domain-channels,errors.ignored-result,errors.placeholder-success"
);

#[test]
fn all_ten_local_rules_share_a_standalone_scan() {
    let root = TempDir::new().unwrap();
    let dir = root.path();
    let source =
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../slopjeger-core/tests/fixtures/local");
    for name in ["api.hpp", "main.cpp", "gtest.cpp"] {
        fs::copy(source.join(name), dir.join(name)).unwrap();
    }
    fs::copy(source.join("policy.toml"), dir.join(".slopjeger.toml")).unwrap();
    let only = format!("--only={M1C_RULES}");
    let args = ["check", ".", &only, "--format=json", "--strict-coverage"];
    let report = json(dir, &args, 0);
    assert_eq!(report["coverage"]["complete"], true);
    assert_eq!(report["coverage"]["stages"]["raw_parse"], 3);
    assert_eq!(report["coverage"]["stages"]["preprocessing"], 3);
    assert_eq!(report["summary"]["findings"], 10);
    assert_eq!(report["summary"]["blocking_findings"], 0);
    let findings = report["findings"].as_array().unwrap();
    for id in M1C_RULES.split(',') {
        assert_eq!(
            findings
                .iter()
                .filter(|finding| finding["rule_id"] == id)
                .count(),
            1,
            "{id}"
        );
    }
    let serial = cli(dir, &args);
    let parallel = cli(dir, &[&args[..], &["--workers=4"]].concat());
    assert_eq!(
        serial.stdout,
        include_bytes!("fixtures/golden/local-rules.json")
    );
    assert_eq!(serial.stdout, parallel.stdout);
    assert!(parallel.status.success());

    let syntax = json(
        dir,
        &["check", ".", "--format=json", "--strict-coverage"],
        0,
    );
    assert_eq!(syntax["coverage"]["stages"]["preprocessing"], 0);
    assert_eq!(syntax["summary"]["findings"], 5);

    let limited = json(dir, &[&args[..], &["--max-file-bytes=256"]].concat(), 2);
    assert_eq!(limited["coverage"]["skipped_files"], 2);
    assert_eq!(limited["summary"]["skip_reasons"]["file_byte_limit"], 2);
    assert_eq!(limited["summary"]["findings"], 1);
    assert_eq!(limited["findings"][0]["rule_id"], "tests.trivial-assertion");

    let main = dir.join("main.cpp");
    let snippet = fs::read_to_string(&main).unwrap().replace(
        "    io::number(path);",
        "    // slopjeger-ignore-next-line[errors.ignored-result]: deliberately discarded\n    io::number(path);",
    );
    fs::write(&main, snippet).unwrap();
    let waived = json(dir, &args, 0);
    assert_eq!(waived["summary"]["findings"], 9);
    assert_eq!(waived["summary"]["suppressed_findings"], 1);
    assert_eq!(waived["suppressions"][0]["status"], "matched");
}

#[test]
fn validates_local_rule_model_configuration() {
    let root = TempDir::new().unwrap();
    let dir = root.path();
    let policy = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../slopjeger-core/tests/fixtures/local/policy.toml");
    let policy = fs::read_to_string(policy).unwrap();
    for invalid in [
        policy.replace(
            "contract = \"logging\"",
            "contract = \"logging\"\nsuccess = 0",
        ),
        policy.replace("result_type = \"void\"", "result_type = \"int\""),
        policy.replace("success = 1", ""),
        policy.replace("::DomainError", "DomainError*"),
    ] {
        fs::write(dir.join(".slopjeger.toml"), invalid).unwrap();
        assert_eq!(
            json(dir, &["check", "--format=json"], 2)["errors"][0]["code"],
            "invalid_configuration"
        );
    }
}

fn project_fixture(name: &str) -> std::path::PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures")
        .join(name)
}

fn original(root: &Path, site: &Value) -> String {
    let path = root.join(site["path"].as_str().unwrap());
    let bytes = fs::read(path).unwrap();
    let range = &site["range"];
    let start = range["start_byte"].as_u64().unwrap() as usize;
    let end = range["end_byte"].as_u64().unwrap() as usize;
    std::str::from_utf8(&bytes[start..end]).unwrap().to_owned()
}

#[test]
fn project_graph_keeps_typed_witnesses_separate_and_requires_merge_evidence() {
    let root = project_fixture("project-graph");
    let args = [
        "check",
        "--only=architecture.forbidden-dependency",
        "--format=json",
    ];
    let one = cli(&root, &args);
    let parallel = cli(&root, &[&args[..], &["--workers", "4"]].concat());
    assert!(one.status.success() && parallel.status.success());
    assert_eq!(one.stdout, parallel.stdout);
    assert_eq!(
        one.stdout,
        include_bytes!("fixtures/golden/project-graph.json")
    );
    let report: Value = serde_json::from_slice(&one.stdout).unwrap();
    let project = &report["project"];
    assert_eq!(report["summary"]["findings"], 2);
    assert_eq!(report["summary"]["blocking_findings"], 0);
    let body = &report["findings"][0];
    assert_eq!(original(&root, body), "::store::read()");
    let edges = project["edges"].as_array().unwrap();
    let edge = |kind: &str, spelling: &str| {
        edges
            .iter()
            .find(|edge| edge["kind"] == kind && original(&root, &edge["site"]) == spelling)
            .unwrap()
    };
    let read = edges
        .iter()
        .find(|edge| {
            edge["site"]["path"] == "app/main.cpp"
                && edge["kind"] == "direct_call"
                && original(&root, &edge["site"]) == "::store::read()"
        })
        .unwrap();
    assert_eq!(
        original(&root, &read["selected_declaration"]),
        "int read();"
    );
    assert_eq!(read["definition"]["path"], "store/read.cpp");
    assert_eq!(original(&root, &read["definition"]), "int read()");
    assert!(edge("direct_call", "::store::detached()")["definition"].is_null());
    let ambiguous = edge("direct_call", "::store::ambiguous(arg)");
    assert_eq!(ambiguous["resolution"], "candidate");
    assert_eq!(ambiguous["candidates"].as_array().unwrap().len(), 2);
    assert!(!report["coverage"]["complete"].as_bool().unwrap());
    assert_eq!(
        edge("function_reference", "&::store::read")["target_path"],
        "api/store.hpp"
    );
    assert_eq!(
        original(
            &root,
            &edge("type_use", "store::Token")["selected_declaration"]
        ),
        "Token"
    );
    let local: Vec<_> = edges
        .iter()
        .filter_map(|edge| edge["internal_entry"].as_str())
        .collect();
    assert_eq!(local, ["app/main.cpp", "store/read.cpp"]);
    let cycle = &project["cycles"][0];
    assert_eq!(
        cycle["components"],
        serde_json::json!(["app", "store", "app"])
    );
    let sites: Vec<_> = cycle["edges"]
        .as_array()
        .unwrap()
        .iter()
        .map(|index| original(&root, &edges[index.as_u64().unwrap() as usize]["site"]))
        .collect();
    assert_eq!(sites, ["::store::read()", "::app::mirror()"]);

    let selected = |paths: [&str; 2]| {
        let report = cli(&root, &[&args[..], &paths].concat());
        assert!(report.status.success());
        report.stdout
    };
    assert_eq!(
        selected(["app/main.cpp", "store/read.cpp"]),
        selected(["store/read.cpp", "app/main.cpp"])
    );
}

#[test]
fn mutually_exclusive_preprocessor_arms_cannot_establish_a_component_cycle() {
    let root = TempDir::new().unwrap();
    let dir = root.path();
    for (file, text) in [
        (
            ".slopjeger.toml",
            r#"
[architecture]
cycle_kinds = ["include"]
[[architecture.components]]
name = "a"
paths = ["a.hpp"]
[[architecture.components]]
name = "b"
paths = ["b.hpp"]
"#,
        ),
        (
            "a.hpp",
            "#pragma once\n#if defined(PICK)\n#include \"b.hpp\"\n#endif\n",
        ),
        (
            "b.hpp",
            "#pragma once\n#if !defined(PICK)\n#include \"a.hpp\"\n#endif\n",
        ),
        ("first.cpp", "#define PICK 1\n#include \"a.hpp\"\n"),
        ("second.cpp", "#include \"b.hpp\"\n"),
    ] {
        fs::write(dir.join(file), text).unwrap();
    }
    let args = [
        "check",
        "--only=architecture.forbidden-dependency",
        "--format=json",
    ];
    let report = json(dir, &args, 0);
    assert!(report["project"]["cycles"].is_null());
    let edges = report["project"]["edges"].as_array().unwrap();
    assert!(edges
        .iter()
        .any(|edge| edge["site"]["path"] == "a.hpp" && edge["target_path"] == "b.hpp"));
    assert!(edges
        .iter()
        .any(|edge| edge["site"]["path"] == "b.hpp" && edge["target_path"] == "a.hpp"));
    fs::write(
        dir.join("b.hpp"),
        "#pragma once\n#if defined(PICK)\n#include \"a.hpp\"\n#endif\n",
    )
    .unwrap();
    let report = json(dir, &args, 0);
    assert_eq!(report["project"]["cycles"].as_array().unwrap().len(), 1);
}

#[test]
fn project_clones_group_three_definitions_and_preserve_calls_literals_and_bindings() {
    let root = project_fixture("project-clones");
    let args = ["check", "--only=design.duplicate-body", "--format=json"];
    let output = cli(&root, &args);
    assert!(output.status.success());
    assert_eq!(
        output.stdout,
        include_bytes!("fixtures/golden/project-clones.json")
    );
    let report: Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(report["summary"]["findings"], 1);
    let group = &report["findings"][0];
    assert_eq!(original(&root, group), "int alpha(int first, int second)");
    let peers: Vec<_> = group["related_locations"]
        .as_array()
        .unwrap()
        .iter()
        .map(|site| original(&root, site))
        .collect();
    assert_eq!(
        peers,
        ["int beta(int x, int y)", "int gamma(int lhs, int rhs)"]
    );
    let syntax = json(&root, &["check", "--format=json"], 0);
    assert!(syntax["project"].is_null());
    assert_eq!(syntax["coverage"]["stages"]["project_index"], 0);
    assert_eq!(syntax["coverage"]["stages"]["preprocessing"], 0);
}

#[test]
fn convention_peer_thresholds_exclude_the_outlier_declarations_and_adapters() {
    let fixture = project_fixture("project-conventions");
    let args = ["conventions", "--format=json"];
    let output = cli(&fixture, &args);
    assert!(output.status.success());
    assert_eq!(
        output.stdout,
        include_bytes!("fixtures/golden/project-conventions.json")
    );
    let partial = cli(
        &fixture,
        &[
            "conventions",
            "operations.cpp",
            "--strict-coverage",
            "--format=json",
        ],
    );
    assert_eq!(partial.status.code(), Some(2));
    assert_eq!(
        partial.stdout,
        include_bytes!("fixtures/golden/project-conventions-incomplete.json")
    );

    let root = TempDir::new().unwrap();
    let dir = root.path();
    let policy = fs::read_to_string(fixture.join(".slopjeger.toml")).unwrap();
    let source = fs::read_to_string(fixture.join("operations.cpp")).unwrap();
    fs::copy(fixture.join("adapter.cpp"), dir.join("adapter.cpp")).unwrap();
    fs::write(
        dir.join(".slopjeger.toml"),
        policy.replace("\"unknown4\"", "\"unknown4\", \"unknown5\""),
    )
    .unwrap();
    fs::write(
        dir.join("operations.cpp"),
        format!("{source}\nint unknown5() {{ return 1; }}\n"),
    )
    .unwrap();
    let report = json(dir, &args, 0);
    assert_eq!(report["project"]["cohorts"][0]["eligible"], 12);
    assert_eq!(report["project"]["cohorts"][0]["known"], 7);
    assert_eq!(report["summary"]["findings"], 0);

    let source = source
        .replace(
            "std::expected<void, Error> fourth() { return {}; }",
            "int fourth() { return 0; }",
        )
        .replace(
            "std::expected<void, Error> fifth() { return {}; }",
            "int fifth() { return 0; }",
        );
    let policy = format!("{policy}\n{}", ["fourth", "fifth"].map(|name| format!(
        "\n[[models.functions]]\nname='{name}'\nparameter_types=[]\nresult_type='int'\ncontract='status'\nsuccess=0\n"
    )).join(""));
    fs::write(dir.join(".slopjeger.toml"), policy).unwrap();
    // Each status candidate sees three expected peers and three status peers.
    fs::write(dir.join("operations.cpp"), source).unwrap();
    let report = json(dir, &args, 0);
    assert_eq!(
        report["project"]["cohorts"][0]["carriers"],
        serde_json::json!({"expected": 3, "status": 4})
    );
    assert_eq!(report["summary"]["findings"], 0);
}

#[test]
fn architecture_uses_literal_paths_and_separates_macro_invocation_and_replacement() {
    let root = TempDir::new().unwrap();
    let dir = root.path();
    fs::write(
        dir.join(".slopjeger.toml"),
        r#"
[[architecture.components]]
name="client"
paths=["client%.cpp"]
[[architecture.components]]
name="library"
paths=["api.hpp"]
[[architecture.forbidden_edges]]
from="client"
to="library"
kinds=["direct_call"]
"#,
    )
    .unwrap();
    let header = "#pragma once\nnamespace lib { int read(int); }\n#define READ(x) lib::read(x)\n";
    let source = "#include \"api.hpp\"\nint entry(int value) { return READ(value); }\n";
    fs::write(dir.join("api.hpp"), header).unwrap();
    fs::write(dir.join("client%.cpp"), source).unwrap();
    let args = [
        "check",
        "--only=architecture.forbidden-dependency",
        "--strict-coverage",
        "--format=json",
    ];
    let report = json(dir, &args, 0);
    assert_eq!(report["summary"]["findings"], 1);
    let finding = &report["findings"][0];
    assert_eq!(finding["path"], "client%25.cpp");
    let range = &finding["range"];
    assert_eq!(range["start_byte"], source.find("READ").unwrap());
    assert_eq!(
        range["end_byte"],
        source.find("READ").unwrap() + "READ(value)".len()
    );
    let related = finding["related_locations"].as_array().unwrap();
    assert!(related.iter().any(|site| site["role"] == "macro_invocation"
        && site["path"] == "client%25.cpp"
        && site["range"] == *range));
    assert!(related
        .iter()
        .any(|site| site["role"] == "macro_replacement" && original(dir, site) == "lib::read(x)"));

    fs::write(dir.join("client%.cpp"), "#include \"api.hpp\"\nint entry(int value) {\n// slopjeger-ignore-next-line[architecture.forbidden-dependency]: stable ABI shim\nreturn READ(value);\n}\n").unwrap();
    let report = json(dir, &args, 0);
    assert_eq!(report["summary"]["findings"], 0);
    assert_eq!(report["suppressions"][0]["status"], "matched");
}

#[test]
fn convention_coverage_stays_local_to_each_configured_family() {
    let fixture = project_fixture("project-conventions");
    let root = TempDir::new().unwrap();
    let dir = root.path();
    let policy = fs::read_to_string(fixture.join(".slopjeger.toml")).unwrap();
    fs::write(
        dir.join(".slopjeger.toml"),
        policy.replace("*.cpp", "operations.cpp"),
    )
    .unwrap();
    fs::copy(fixture.join("operations.cpp"), dir.join("operations.cpp")).unwrap();
    fs::write(dir.join("unrelated.cpp"), "int broken( {").unwrap();
    let args = ["conventions", "--format=json"];
    let report = json(dir, &args, 0);
    assert_eq!(report["coverage"]["complete"], false);
    assert_eq!(report["coverage"]["stages"]["preprocessing"], 1);
    assert_eq!(report["project"]["cohorts"][0]["complete"], true);
    assert_eq!(report["summary"]["findings"], 2);

    fs::write(dir.join(".slopjeger.toml"), policy).unwrap();
    let report = json(dir, &args, 0);
    assert_eq!(report["project"]["cohorts"][0]["complete"], false);
    assert_eq!(report["summary"]["findings"], 0);
}

#[test]
fn project_review_definition_links_ignore_overloads_with_different_arity() {
    let root = TempDir::new().unwrap();
    let dir = root.path();
    fs::write(
        dir.join(".slopjeger.toml"),
        r#"
[[architecture.components]]
name = "caller"
paths = ["main.cpp"]
[[architecture.components]]
name = "implementation"
paths = ["impl.cpp"]
[[architecture.forbidden_edges]]
from = "caller"
to = "implementation"
kinds = ["direct_call"]
"#,
    )
    .unwrap();
    fs::write(
        dir.join("api.hpp"),
        "#pragma once\nint f();\nint f(int (*cb)(int));\n",
    )
    .unwrap();
    fs::write(
        dir.join("impl.cpp"),
        "#include \"api.hpp\"\nint f() { return 1; }\n",
    )
    .unwrap();
    fs::write(
        dir.join("main.cpp"),
        "#include \"api.hpp\"\nint caller() { return ::f(); }\n",
    )
    .unwrap();
    let report = json(
        dir,
        &[
            "check",
            "--only=architecture.forbidden-dependency",
            "--strict-coverage",
            "--format=json",
        ],
        0,
    );
    assert_eq!(report["summary"]["findings"], 1);
    let finding = &report["findings"][0];
    assert_eq!(original(dir, finding), "::f()");
    let witnesses = finding["related_locations"].as_array().unwrap();
    assert!(witnesses
        .iter()
        .any(|site| site["role"] == "selected_definition"
            && site["path"] == "impl.cpp"
            && original(dir, site) == "int f()"));
}

#[test]
fn project_review_unsupported_overload_counts_as_an_unknown_operation() {
    let root = TempDir::new().unwrap();
    let dir = root.path();
    let fixture = project_fixture("project-conventions");
    fs::copy(fixture.join(".slopjeger.toml"), dir.join(".slopjeger.toml")).unwrap();
    fs::copy(fixture.join("adapter.cpp"), dir.join("adapter.cpp")).unwrap();
    let source = fs::read_to_string(fixture.join("operations.cpp")).unwrap();
    let args = ["conventions", "--format=json"];
    fs::write(dir.join("operations.cpp"), &source).unwrap();
    assert_eq!(json(dir, &args, 0)["summary"]["findings"], 2);
    for overload in [
        "int first(int value) noexcept { return value; }",
        "int* first(int*) { return nullptr; }",
        "template <typename T> int first(T) { return 0; }",
    ] {
        fs::write(
            dir.join("operations.cpp"),
            format!("{source}\n{overload}\n"),
        )
        .unwrap();
        let report = json(dir, &args, 0);
        let cohort = &report["project"]["cohorts"][0];
        assert_eq!(cohort["known"], 6, "{overload}");
        assert_eq!(cohort["unknown"], 5);
        assert_eq!(report["summary"]["findings"], 0);
    }
}

#[test]
fn project_review_component_overlap_marks_the_observing_selection_partial() {
    let root = TempDir::new().unwrap();
    let dir = root.path();
    fs::write(
        dir.join(".slopjeger.toml"),
        r#"
[[architecture.components]]
name = "entry"
paths = ["a.cpp", "b.hpp"]
[[architecture.components]]
name = "first"
paths = ["c.hpp"]
[[architecture.components]]
name = "second"
paths = ["c.hpp"]
"#,
    )
    .unwrap();
    fs::write(dir.join("a.cpp"), "#include \"b.hpp\"\n").unwrap();
    fs::write(dir.join("b.hpp"), "#include \"c.hpp\"\n").unwrap();
    fs::write(dir.join("c.hpp"), "#pragma once\n").unwrap();
    let report = json(
        dir,
        &[
            "check",
            "a.cpp",
            "--only=architecture.forbidden-dependency",
            "--strict-coverage",
            "--format=json",
        ],
        2,
    );
    assert_eq!(report["coverage"]["partial_files"], 1);
    let issue = &report["coverage"]["issues"][0];
    assert_eq!(issue["path"], "a.cpp");
    assert_eq!(issue["reason"], "ambiguous_component");
    assert_eq!(issue["location"]["path"], "b.hpp");
    assert_eq!(original(dir, &issue["location"]), "\"c.hpp\"");
}

#[test]
fn project_review_clone_lookup_gaps_only_count_for_eligible_bodies() {
    let root = TempDir::new().unwrap();
    let dir = root.path();
    let candidates = r#"
int first(int value) {
    int result = ::lib::f(value);
    result = result + 2;
    return result * 3;
}
int second(int input) {
    int copy = ::lib::f(input);
    copy = copy + 2;
    return copy * 3;
}
int short_body(int value) { return ::lib::f(value); }
int nested_body(int value) {
    int result = ::lib::f(value);
    if (value) { result = 2; }
    return result * 3;
}
"#;
    let args = [
        "check",
        "--only=design.duplicate-body",
        "--strict-coverage",
        "--format=json",
    ];
    fs::write(
        dir.join("main.cpp"),
        format!("namespace lib {{ int f(int); int f(char); }}\n{candidates}"),
    )
    .unwrap();
    let report = json(dir, &args, 2);
    let issues = report["coverage"]["issues"].as_array().unwrap();
    assert_eq!(issues.len(), 2);
    for (issue, spelling) in issues.iter().zip(["::lib::f(value)", "::lib::f(input)"]) {
        assert_eq!(issue["reason"], "unresolved_clone_callee");
        assert_eq!(issue["path"], "main.cpp");
        assert_eq!(original(dir, &issue["location"]), spelling);
    }
    assert_eq!(report["summary"]["findings"], 0);
    fs::write(
        dir.join("main.cpp"),
        format!("namespace lib {{ int f(int); }}\n{candidates}"),
    )
    .unwrap();
    let report = json(dir, &args, 0);
    assert_eq!(report["summary"]["findings"], 1);
}

#[test]
fn project_review_contextual_edge_gaps_belong_to_the_entry_that_activated_them() {
    let root = TempDir::new().unwrap();
    let dir = root.path();
    fs::write(
        dir.join("a.cpp"),
        "#define ACTIVE 1\n#include \"lib.hpp\"\n",
    )
    .unwrap();
    fs::write(
        dir.join("lib.hpp"),
        "#ifdef ACTIVE\nint active() { return ::unknown(); }\n#endif\n",
    )
    .unwrap();
    let args = [
        "check",
        "--only=architecture.forbidden-dependency",
        "--strict-coverage",
        "--format=json",
    ];
    let report = json(dir, &args, 2);
    assert_eq!(report["coverage"]["analyzed_files"], 1);
    assert_eq!(report["coverage"]["partial_files"], 1);
    let issue = &report["coverage"]["issues"][0];
    assert_eq!(issue["path"], "a.cpp");
    assert_eq!(issue["reason"], "unresolved_project_edge");
    assert_eq!(issue["location"]["path"], "lib.hpp");
    assert_eq!(original(dir, &issue["location"]), "::unknown()");
    let standalone = json(dir, &[&args[..], &["lib.hpp"]].concat(), 0);
    assert_eq!(standalone["coverage"]["complete"], true);
}

#[test]
fn project_review_clone_preprocessing_skips_test_entries_but_respects_production_includes() {
    let root = TempDir::new().unwrap();
    let dir = root.path();
    fs::write(
        dir.join(".slopjeger.toml"),
        "[scan]\ngtest_paths = ['test.cpp']\n",
    )
    .unwrap();
    fs::write(dir.join("test.cpp"), "#include <gtest/gtest.h>\n").unwrap();
    fs::write(dir.join("main.cpp"), "int f() { return 0; }\n").unwrap();
    let args = [
        "check",
        "--only=design.duplicate-body",
        "--strict-coverage",
        "--format=json",
    ];
    let report = json(dir, &args, 0);
    assert_eq!(report["coverage"]["analyzed_files"], 2);
    assert_eq!(report["coverage"]["stages"]["preprocessing"], 1);
    assert_eq!(report["coverage"]["stages"]["project_index"], 1);

    let graph = json(
        dir,
        &[
            "check",
            "--only=design.duplicate-body,architecture.forbidden-dependency",
            "--strict-coverage",
            "--format=json",
        ],
        2,
    );
    assert_eq!(graph["coverage"]["stages"]["preprocessing"], 2);
    assert_eq!(graph["coverage"]["issues"][0]["path"], "test.cpp");

    fs::write(dir.join("main.cpp"), "#include \"test.cpp\"\n").unwrap();
    let report = json(dir, &args, 2);
    assert_eq!(report["coverage"]["stages"]["preprocessing"], 1);
    let issue = &report["coverage"]["issues"][0];
    assert_eq!(issue["path"], "main.cpp");
    assert_eq!(issue["reason"], "missing_include");
    assert_eq!(issue["location"]["path"], "test.cpp");
    assert_eq!(original(dir, &issue["location"]), "<gtest/gtest.h>");
}

#[test]
fn project_review_counts_out_of_line_definitions_as_unknown_peers() {
    let root = TempDir::new().unwrap();
    let dir = root.path();
    let fixture = project_fixture("project-conventions");
    let policy = fs::read_to_string(fixture.join(".slopjeger.toml")).unwrap();
    let source = fs::read_to_string(fixture.join("operations.cpp")).unwrap();
    let args = ["conventions", "--format=json"];
    for definition in [
        "namespace ops { Status unknown5() { return 1; } }",
        "Status ops::unknown5() { return 1; }",
    ] {
        fs::write(
            dir.join(".slopjeger.toml"),
            policy.replace("\"unknown4\"", "\"unknown4\", \"ops::unknown5\""),
        )
        .unwrap();
        fs::write(
            dir.join("operations.cpp"),
            format!("{source}\nnamespace ops {{ Status unknown5(); }}\n{definition}\n"),
        )
        .unwrap();
        let report = json(dir, &args, 0);
        let cohort = &report["project"]["cohorts"][0];
        assert_eq!(cohort["eligible"], 12, "{definition}");
        assert_eq!(cohort["unknown"], 5);
        assert_eq!(report["summary"]["findings"], 0);
    }
}

#[test]
fn project_review_links_definitions_through_a_shared_header_guard() {
    let root = TempDir::new().unwrap();
    let dir = root.path();
    fs::write(
        dir.join(".slopjeger.toml"),
        r#"
[[architecture.components]]
name = "caller"
paths = ["main.cpp"]
[[architecture.components]]
name = "api"
paths = ["api.hpp"]
[[architecture.components]]
name = "implementation"
paths = ["impl.cpp"]
[[architecture.forbidden_edges]]
from = "caller"
to = "implementation"
kinds = ["direct_call"]
"#,
    )
    .unwrap();
    fs::write(
        dir.join("api.hpp"),
        "#ifndef API_HPP\n#define API_HPP\nint run();\n#endif\n",
    )
    .unwrap();
    fs::write(
        dir.join("main.cpp"),
        "#include \"api.hpp\"\nint caller() { return ::run(); }\n",
    )
    .unwrap();
    let args = [
        "check",
        "--only=architecture.forbidden-dependency",
        "--strict-coverage",
        "--format=json",
    ];
    for (definition, findings) in [
        ("#include \"api.hpp\"\nint run() { return 1; }\n", 1),
        ("#include \"api.hpp\"\nint run() {\n#ifdef FEATURE\nreturn 2;\n#else\nreturn 1;\n#endif\n}\n", 1),
        ("#include \"api.hpp\"\n#define LOCAL_FEATURE\n#ifdef LOCAL_FEATURE\nint run() { return 1; }\n#endif\n", 0),
        ("#include \"api.hpp\"\n#define LOCAL_FEATURE\nint run()\n#ifdef LOCAL_FEATURE\n{ return 1; }\n#endif\n", 0),
    ] {
        fs::write(dir.join("impl.cpp"), definition).unwrap();
        let report = json(dir, &args, 0);
        assert_eq!(report["summary"]["findings"], findings, "{definition}");
        if findings > 0 {
            let finding = &report["findings"][0];
            assert_eq!(original(dir, finding), "::run()");
            assert!(finding["related_locations"].as_array().unwrap().iter().any(|site|
                site["role"] == "selected_definition" && site["path"] == "impl.cpp"
                    && original(dir, site) == "int run()"));
        }
    }
}

#[test]
fn project_review_header_directives_match_in_the_active_includer_context() {
    let root = TempDir::new().unwrap();
    let dir = root.path();
    fs::write(
        dir.join(".slopjeger.toml"),
        r#"
[[architecture.components]]
name = "client"
paths = ["client.hpp", "control.hpp"]
[[architecture.components]]
name = "library"
paths = ["api.hpp"]
[[architecture.forbidden_edges]]
from = "client"
to = "library"
kinds = ["direct_call"]
"#,
    )
    .unwrap();
    fs::write(dir.join("api.hpp"), "#pragma once\nint run();\n").unwrap();
    fs::write(
        dir.join("main.cpp"),
        "#define FEATURE 1\n#include \"client.hpp\"\n",
    )
    .unwrap();
    fs::write(
        dir.join("second.cpp"),
        "#define FEATURE 1\n#include \"client.hpp\"\n",
    )
    .unwrap();
    let directive =
        "// slopjeger-ignore-next-line[architecture.forbidden-dependency]: legacy entry";
    let active = format!("#include \"api.hpp\"\n#ifdef FEATURE\ninline int client() {{\n{directive}\nreturn ::run();\n}}\n#endif\n");
    fs::write(dir.join("client.hpp"), &active).unwrap();
    fs::write(
        dir.join("control.hpp"),
        "#include \"api.hpp\"\ninline int control() {\n\nreturn ::run();\n}\n",
    )
    .unwrap();
    let args = [
        "check",
        "--only=architecture.forbidden-dependency",
        "--strict-coverage",
        "--format=json",
    ];
    let report = json(dir, &args, 0);
    assert_eq!(report["summary"]["findings"], 1);
    assert_eq!(report["findings"][0]["path"], "control.hpp");
    assert_eq!(report["summary"]["suppressed_findings"], 1);
    let audit = report["suppressions"].as_array().unwrap();
    assert_eq!(audit.len(), 1);
    assert_eq!(audit[0]["status"], "matched");
    assert_eq!(audit[0]["path"], "client.hpp");
    assert_eq!(audit[0]["matches"].as_array().unwrap().len(), 1);
    assert_eq!(original(dir, &audit[0]), directive);
    let parallel = json(dir, &[&args[..], &["--workers", "4"]].concat(), 0);
    assert_eq!(report, parallel);

    let header_only = json(dir, &[&args[..], &["client.hpp"]].concat(), 0);
    assert_eq!(header_only["summary"]["findings"], 0);
    assert!(header_only["suppressions"].as_array().unwrap().is_empty());
    fs::write(dir.join("client.hpp"), active.replace(directive, "")).unwrap();
    let report = json(dir, &args, 0);
    assert_eq!(report["summary"]["findings"], 2);
}

#[test]
fn project_review_resolves_relative_qualified_function_addresses() {
    let root = TempDir::new().unwrap();
    let dir = root.path();
    fs::write(
        dir.join(".slopjeger.toml"),
        r#"
[[architecture.components]]
name = "caller"
paths = ["main.cpp"]
[[architecture.components]]
name = "api"
paths = ["api.hpp"]
[[architecture.forbidden_edges]]
from = "caller"
to = "api"
kinds = ["function_reference"]
"#,
    )
    .unwrap();
    fs::write(dir.join("api.hpp"), "namespace api { int run(); }\n").unwrap();
    for address in ["&api::run", "&::api::run"] {
        fs::write(
            dir.join("main.cpp"),
            format!("#include \"api.hpp\"\nvoid caller() {{ auto callback = {address}; }}\n"),
        )
        .unwrap();
        let report = json(
            dir,
            &[
                "check",
                "--only=architecture.forbidden-dependency",
                "--strict-coverage",
                "--format=json",
            ],
            0,
        );
        assert_eq!(report["summary"]["findings"], 1);
        assert_eq!(original(dir, &report["findings"][0]), address);
        assert_eq!(
            original(dir, &report["findings"][0]["related_locations"][0]),
            "int run();"
        );
    }
}

#[test]
fn project_review_clone_lookup_accepts_global_unqualified_nullary_calls() {
    let root = TempDir::new().unwrap();
    let dir = root.path();
    let args = [
        "check",
        "--only=design.duplicate-body",
        "--strict-coverage",
        "--format=json",
    ];
    let source = "int run();\nint first() { int i = run(); i = i + 1; return i * 2; }\nint second() { int j = run(); j = j + 1; return j * 2; }\n";
    for contents in [source.to_owned(), source.replace("= run()", "= ::run()")] {
        fs::write(dir.join("main.cpp"), contents).unwrap();
        let report = json(dir, &args, 0);
        assert_eq!(report["summary"]["findings"], 1);
        assert_eq!(
            report["findings"][0]["related_locations"]
                .as_array()
                .unwrap()
                .len(),
            1
        );
    }
}
