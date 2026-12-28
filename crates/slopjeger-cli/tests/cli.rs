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
    assert_eq!(list.lines().count(), 5);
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
