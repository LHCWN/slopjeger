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
        assert!(!String::from_utf8_lossy(&output.stderr).contains("slopjeger: "));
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
    assert_eq!(list.lines().count(), 10);
    for line in list.lines() {
        let (id, _) = line.split_once('\t').unwrap();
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
    "errors.mixed-domain-channels,errors.ignored-result,slop.placeholder-success"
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
