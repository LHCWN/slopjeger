use slopjeger_core::config::{Overrides, Settings};
use slopjeger_core::diagnostic::{Location, Report};
use slopjeger_core::engine::{scan, scan_git_snapshots, GitScan, ScanOptions};
use slopjeger_core::source::{Exclusions, FilesystemSnapshot, GitSnapshots, Snapshot};
use std::ffi::OsStr;
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use tempfile::TempDir;

const BRANCH: &str = include_str!("fixtures/branch-clone/main.cpp");
const CALLER: &str = include_str!("fixtures/lossy-conversion/main.cpp");
const HEADER: &str = include_str!("fixtures/lossy-conversion/include/api.hpp");
const CONFIG: &str = include_str!("fixtures/lossy-conversion/.slopjeger.toml");

fn git(root: &Path, args: &[&str]) -> Vec<u8> {
    git_with_input(root, args, &[])
}

fn git_with_input(root: &Path, args: &[&str], input: &[u8]) -> Vec<u8> {
    let mut command = Command::new("git");
    for (name, _) in std::env::vars_os() {
        if name
            .to_string_lossy()
            .to_ascii_uppercase()
            .starts_with("GIT_")
        {
            command.env_remove(name);
        }
    }
    let mut child = command
        .current_dir(root)
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .env("GIT_CONFIG_GLOBAL", root.join(".git/unused-global-config"))
        .args([
            "-c",
            "user.name=Fixture",
            "-c",
            "user.email=fixture@example.test",
            "-c",
            "core.autocrlf=false",
            "-c",
            "commit.gpgsign=false",
            "-c",
            "tag.gpgsign=false",
        ])
        .args(args)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("Git is required for the two-snapshot integration tests");
    child.stdin.take().unwrap().write_all(input).unwrap();
    let output = child.wait_with_output().unwrap();
    assert!(
        output.status.success(),
        "git {args:?}: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    output.stdout
}

fn write_files(root: &Path, files: &[(&str, &[u8])]) {
    for (path, bytes) in files {
        let path = root.join(path);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, bytes).unwrap();
    }
}

fn settings() -> Settings {
    Settings::new(
        CONFIG,
        "excluded/**\n",
        Overrides {
            only: vec!["bug.branch-clone".into(), "errors.lossy-conversion".into()],
            max_file_bytes: Some(2_048),
            ..Overrides::default()
        },
    )
    .unwrap()
}

fn run(
    root: &Path,
    base: &str,
    selection: &[PathBuf],
    settings: &Settings,
    workers: usize,
) -> GitScan {
    scan_git_snapshots(root, OsStr::new(base), selection, settings, workers)
        .unwrap_or_else(|report| panic!("{:?}", report.errors))
}

fn equivalent(report: &Report, files: &[(&str, &[u8])], settings: &Settings, paths: &[PathBuf]) {
    let root = TempDir::new().unwrap();
    write_files(root.path(), files);
    let mut snapshot = FilesystemSnapshot::new(root.path()).unwrap();
    snapshot.select(paths).unwrap();
    let mut expected = scan(
        &snapshot,
        settings,
        ScanOptions {
            workers: 1,
            partial_selection: snapshot.is_partial_selection(),
        },
    );
    assert_eq!(report.coverage.stages.git, 1);
    expected.coverage.stages.git = 1;
    assert_eq!(
        serde_json::to_value(report).unwrap(),
        serde_json::to_value(expected).unwrap()
    );
}

#[test]
fn base_and_worktree_match_independently_materialized_scans() {
    let repo = TempDir::new().unwrap();
    let root = repo.path().join("project λ");
    git(repo.path(), &["init", "--template="]);
    let clean = BRANCH.replacen("return 1;", "return 2;", 1);
    let caller = CALLER.replace('\n', "\r\n");
    let shared: &[(&str, &[u8])] = &[
        ("mode.cpp", BRANCH.as_bytes()),
        ("caller.cpp", caller.as_bytes()),
        ("ignored-tracked.cpp", clean.as_bytes()),
        ("excluded/skip.cpp", BRANCH.as_bytes()),
        ("oversized.hpp", &[b' '; 2049]),
        ("invalid.cpp", b"\x80"),
    ];
    let base: Vec<_> = shared
        .iter()
        .copied()
        .chain([
            ("staged.cpp", clean.as_bytes()),
            ("moved %λ.cpp", BRANCH.as_bytes()),
            ("deleted.cpp", BRANCH.as_bytes()),
            ("include/api.hpp", HEADER.as_bytes()),
        ])
        .collect();
    write_files(&root, &base);
    write_files(
        repo.path(),
        &[
            ("outside.cpp", BRANCH.as_bytes()),
            (".gitignore", b"ignored-*.cpp\n"),
        ],
    );
    git(repo.path(), &["add", "-A"]);
    git(repo.path(), &["add", "-f", "project λ/ignored-tracked.cpp"]);
    git(repo.path(), &["commit", "-m", "base"]);
    let base_oid = git(repo.path(), &["rev-parse", "HEAD"]);
    git(repo.path(), &["tag", "-a", "selected-base", "-m", "base"]);
    git(
        repo.path(),
        &["commit", "--allow-empty", "-m", "different revision"],
    );

    fs::write(root.join("mode.cpp"), &clean).unwrap();
    fs::write(root.join("staged.cpp"), BRANCH).unwrap();
    git(&root, &["add", "mode.cpp", "staged.cpp"]);
    fs::write(root.join("mode.cpp"), BRANCH).unwrap();
    git(&root, &["mv", "moved %λ.cpp", "renamed %λ.cpp"]);
    git(&root, &["rm", "include/api.hpp"]);
    fs::remove_file(root.join("deleted.cpp")).unwrap();
    write_files(
        &root,
        &[
            ("untracked.cpp", BRANCH.as_bytes()),
            ("ignored-new.cpp", BRANCH.as_bytes()),
        ],
    );
    let current: Vec<_> = shared
        .iter()
        .copied()
        .chain([
            ("staged.cpp", BRANCH.as_bytes()),
            ("renamed %λ.cpp", BRANCH.as_bytes()),
            ("untracked.cpp", BRANCH.as_bytes()),
        ])
        .collect();
    let status = git(
        repo.path(),
        &["status", "--porcelain=v1", "-z", "--ignored"],
    );
    let index = fs::read(repo.path().join(".git/index")).unwrap();

    let settings = settings();
    let comparison = run(&root, "selected-base", &[], &settings, 4);
    assert_eq!(
        comparison.snapshots.base().revision(),
        String::from_utf8(base_oid).unwrap().trim_end()
    );
    equivalent(&comparison.base, &base, &settings, &[]);
    equivalent(&comparison.worktree, &current, &settings, &[]);
    assert_eq!(comparison.base.coverage.skipped_files, 2);
    assert_eq!(comparison.worktree.coverage.skipped_files, 2);
    assert!(comparison
        .worktree
        .coverage
        .issues
        .iter()
        .any(|issue| { issue.path == "caller.cpp" && issue.reason == "missing_include" }));
    assert!(!comparison
        .worktree
        .findings
        .iter()
        .any(|finding| finding.rule_id == "errors.lossy-conversion"));

    let selected = [PathBuf::from("caller.cpp")];
    let partial = run(&root, "HEAD^", &selected, &settings, 1);
    equivalent(&partial.base, &base, &settings, &selected);
    equivalent(&partial.worktree, &current, &settings, &selected);
    let finding = &partial.base.findings[0];
    assert_eq!(finding.rule_id, "errors.lossy-conversion");
    assert_eq!(finding.path, "caller.cpp");
    assert_eq!(
        &caller[finding.range.start_byte..finding.range.end_byte],
        "return std::nullopt;"
    );
    let witness = |role| -> &Location {
        finding
            .related_locations
            .iter()
            .find(|site| site.role == Some(role))
            .unwrap()
    };
    let invocation = witness("macro_invocation");
    assert_eq!(invocation.path, "caller.cpp");
    assert_eq!(
        &caller[invocation.range.start_byte..invocation.range.end_byte],
        "OPEN(path)"
    );
    let replacement = witness("macro_replacement");
    assert_eq!(replacement.path, "include/api.hpp");
    assert_eq!(
        &HEADER[replacement.range.start_byte..replacement.range.end_byte],
        "io::open(x)"
    );

    let deleted = run(
        &root,
        "selected-base",
        &[root.join("deleted.cpp")],
        &settings,
        1,
    );
    assert_eq!(deleted.base.findings[0].path, "deleted.cpp");
    assert!(deleted.worktree.coverage.empty_scope);
    assert_eq!(fs::read(repo.path().join(".git/index")).unwrap(), index);
    assert_eq!(
        git(
            repo.path(),
            &["status", "--porcelain=v1", "-z", "--ignored"]
        ),
        status
    );
    for (path, bytes) in current {
        assert_eq!(fs::read(root.join(path)).unwrap(), bytes, "{path}");
    }
    assert!(!root.join("include/api.hpp").exists());

    // An ignored replacement on disk must also stay out of include context.
    write_files(
        repo.path(),
        &[(
            ".git/info/exclude",
            "/project λ/include/api.hpp\n".as_bytes(),
        )],
    );
    write_files(&root, &[("include/api.hpp", HEADER.as_bytes())]);
    let ignored_header = run(&root, "selected-base", &selected, &settings, 1);
    equivalent(&ignored_header.worktree, shared, &settings, &selected);

    git(repo.path(), &["commit", "-m", "remove the old header"]);
    fs::remove_file(repo.path().join(".git/info/exclude")).unwrap();
    let added_header = run(&root, "HEAD", &selected, &settings, 1);
    equivalent(&added_header.base, shared, &settings, &selected);
    equivalent(&added_header.worktree, &base, &settings, &selected);
    assert!(added_header.base.findings.is_empty());
    assert_eq!(
        added_header.worktree.findings[0].rule_id,
        "errors.lossy-conversion"
    );
}

#[test]
fn resolves_the_requested_expression_before_peeling() {
    let repo = TempDir::new().unwrap();
    let root = repo.path();
    git(root, &["init", "--template="]);
    write_files(
        root,
        &[
            ("main.cpp", BRANCH.as_bytes()),
            ("src/real.cpp", BRANCH.as_bytes()),
            ("src^{commit}/other.cpp", BRANCH.as_bytes()),
        ],
    );
    git(root, &["add", "-A"]);
    git(root, &["commit", "-m", "unique base"]);
    let base = String::from_utf8(git(root, &["rev-parse", "HEAD"])).unwrap();
    git(root, &["commit", "--allow-empty", "-m", "later commit"]);
    let settings = settings();
    let comparison = run(root, ":/unique base", &[], &settings, 1);
    assert_eq!(comparison.snapshots.base().revision(), base.trim_end());
    for revision in [
        "no-such-base",
        "--all",
        "HEAD..HEAD",
        "HEAD:main.cpp",
        "HEAD:src",
        "HEAD:src^{commit}",
    ] {
        let result = scan_git_snapshots(root, OsStr::new(revision), &[], &settings, 1);
        let report = result
            .err()
            .unwrap_or_else(|| panic!("accepted {revision}"));
        assert_eq!(report.summary.exit_code, 2);
        assert_eq!(report.errors[0].code, "git_snapshot_failed");
    }
}

#[test]
fn ignored_file_replacing_a_tracked_directory_stays_out_of_both_scopes() {
    let repo = TempDir::new().unwrap();
    let root = repo.path();
    git(root, &["init", "--template="]);
    let caller = CALLER.replace("<api.hpp>", "\"include.hpp\"");
    write_files(
        root,
        &[
            ("caller.cpp", caller.as_bytes()),
            ("valid.cpp", BRANCH.as_bytes()),
            ("include.hpp/old.cpp", BRANCH.as_bytes()),
            (".gitignore", b"/include.hpp\n"),
        ],
    );
    git(root, &["add", "-A"]);
    git(root, &["add", "-f", "include.hpp/old.cpp"]);
    git(root, &["commit", "-m", "base"]);
    fs::remove_file(root.join("include.hpp/old.cpp")).unwrap();
    fs::remove_dir(root.join("include.hpp")).unwrap();
    let header = format!("{HEADER}\n{BRANCH}");
    write_files(root, &[("include.hpp", header.as_bytes())]);

    let settings = settings();
    let files = [
        ("caller.cpp", caller.as_bytes()),
        ("valid.cpp", BRANCH.as_bytes()),
    ];
    for paths in [vec![], vec![PathBuf::from("caller.cpp")]] {
        let comparison = run(root, "HEAD", &paths, &settings, 1);
        equivalent(&comparison.worktree, &files, &settings, &paths);
        assert!(comparison
            .worktree
            .coverage
            .issues
            .iter()
            .any(|issue| { issue.path == "caller.cpp" && issue.reason == "missing_include" }));
    }
    // The same on-disk header becomes eligible once Git admits its exact path.
    git(root, &["add", "-u"]);
    git(root, &["add", "-f", "include.hpp"]);
    let comparison = run(root, "HEAD", &[], &settings, 1);
    assert!(comparison.worktree.findings.iter().any(|finding| {
        finding.rule_id == "errors.lossy-conversion" && finding.path == "caller.cpp"
    }));
}

#[test]
fn missing_blob_fails_only_the_affected_base_inputs() {
    let repo = TempDir::new().unwrap();
    let root = repo.path();
    git(root, &["init", "--template="]);
    write_files(
        root,
        &[
            ("main.cpp", BRANCH.as_bytes()),
            ("caller.cpp", CALLER.as_bytes()),
            ("include/api.hpp", HEADER.as_bytes()),
        ],
    );
    git(root, &["add", "-A"]);
    git(root, &["commit", "-m", "base"]);
    let object = String::from_utf8(git(root, &["rev-parse", "HEAD:include/api.hpp"])).unwrap();
    let (dir, file) = object.trim().split_at(2);
    fs::remove_file(root.join(".git/objects").join(dir).join(file)).unwrap();
    let settings = settings();
    let comparison = run(root, "HEAD", &[], &settings, 4);
    assert_eq!(comparison.base.summary.exit_code, 2);
    assert_eq!(comparison.base.coverage.eligible_files, 3);
    assert_eq!(comparison.base.coverage.analyzed_files, 1);
    assert_eq!(comparison.base.coverage.partial_files, 1);
    assert_eq!(comparison.base.coverage.skipped_files, 1);
    assert!(comparison
        .base
        .errors
        .iter()
        .all(|error| error.code == "source_read_failed"));
    assert!(comparison
        .base
        .coverage
        .issues
        .iter()
        .any(|issue| { issue.path == "include/api.hpp" && issue.reason == "read_failed" }));
    let include_gap = comparison
        .base
        .coverage
        .issues
        .iter()
        .find(|issue| issue.path == "caller.cpp" && issue.reason == "include_read_failed")
        .unwrap()
        .location
        .as_ref()
        .unwrap();
    assert_eq!(include_gap.path, "caller.cpp");
    let range = &include_gap.range;
    assert_eq!(&CALLER[range.start_byte..range.end_byte], "<api.hpp>");
    assert_eq!(comparison.base.findings.len(), 1);
    assert_eq!(comparison.base.findings[0].path, "main.cpp");
    assert_eq!(comparison.worktree.summary.findings, 2);

    let paths = [PathBuf::from("caller.cpp")];
    let selected = run(root, "HEAD", &paths, &settings, 1);
    assert_eq!(selected.base.summary.exit_code, 2);
    assert_eq!(selected.base.coverage.eligible_files, 1);
    assert_eq!(selected.base.coverage.partial_files, 1);
    assert_eq!(
        selected.base.coverage.issues[0].reason,
        "include_read_failed"
    );
    assert_eq!(
        selected.base.coverage.issues[0].location.as_ref(),
        Some(include_gap)
    );

    fs::write(root.join(".slopjeger.toml"), CONFIG).unwrap();
    let review = review(
        root,
        &[
            "--diff",
            "HEAD",
            "--only",
            "bug.branch-clone,errors.lossy-conversion",
        ],
        2,
    );
    assert_eq!(review["errors"][0]["code"], "base_scan_failed");
    assert_eq!(
        review["comparison"]["base_errors"][0]["code"],
        "source_read_failed"
    );
    assert_eq!(
        review["comparison"]["counts"],
        serde_json::json!({
            "introduced": 0, "unchanged": 1, "resolved": 0, "uncertain": 1,
            "suppressed": 0, "baselined": 0, "stale": 0,
        })
    );
    assert_site_bytes(&review["findings"][0], root, b"return std::nullopt;");
}

#[test]
fn incompatible_historical_names_preserve_eligible_siblings() {
    let repo = TempDir::new().unwrap();
    let root = repo.path();
    git(root, &["init", "--template="]);
    write_files(root, &[("valid.cpp", BRANCH.as_bytes())]);
    git(root, &["add", "valid.cpp"]);
    git(root, &["commit", "-m", "current"]);
    let object = String::from_utf8(git(root, &["rev-parse", "HEAD:valid.cpp"])).unwrap();
    let mut subtree = Vec::new();
    for path in [
        &b"raw\xff.cpp"[..],
        b"colon:name.hpp",
        b"back\\slash.cpp",
        b"asset\xff.txt",
    ] {
        write!(subtree, "100644 blob {}\t", object.trim()).unwrap();
        subtree.extend_from_slice(path);
        subtree.push(0);
    }
    for path in [&b"link\xff.hpp"[..], b"link:asset.txt"] {
        write!(subtree, "120000 blob {}\t", object.trim()).unwrap();
        subtree.extend_from_slice(path);
        subtree.push(0);
    }
    // Construct the historical tree without checking those names out.
    let subtree = String::from_utf8(git_with_input(root, &["mktree", "-z"], &subtree)).unwrap();
    let mut tree = git(root, &["ls-tree", "-z", "HEAD"]);
    for path in ["legacy", "excluded"] {
        write!(tree, "040000 tree {}\t{path}\0", subtree.trim()).unwrap();
    }
    let tree = String::from_utf8(git_with_input(root, &["mktree", "-z"], &tree)).unwrap();
    let revision =
        String::from_utf8(git(root, &["commit-tree", tree.trim(), "-m", "historical"])).unwrap();
    let settings = settings();
    let comparison = run(root, revision.trim(), &[], &settings, 4);
    equivalent(
        &comparison.worktree,
        &[("valid.cpp", BRANCH.as_bytes())],
        &settings,
        &[],
    );
    assert_eq!(comparison.base.summary.exit_code, 0);
    assert_eq!(comparison.base.coverage.eligible_files, 4);
    assert_eq!(
        comparison.base.coverage.eligible_bytes,
        4 * BRANCH.len() as u64
    );
    assert_eq!(comparison.base.coverage.excluded_files_or_directories, 3);
    assert_eq!(comparison.base.coverage.excluded[0].path, "excluded");
    for (entry, path) in comparison.base.coverage.excluded[1..]
        .iter()
        .zip(["legacy/link%FF.hpp", "legacy/link:asset.txt"])
    {
        assert_eq!(entry.path, path);
        assert_eq!(entry.reason, "symbolic_link");
    }
    assert!(comparison
        .base
        .findings
        .iter()
        .any(|finding| finding.path == "valid.cpp"));

    let exclude_legacy_files = Settings::new(
        CONFIG,
        "excluded/**\nlegacy/*",
        Overrides {
            only: vec!["bug.branch-clone".into()],
            ..Overrides::default()
        },
    )
    .unwrap();
    let excluded = run(root, revision.trim(), &[], &exclude_legacy_files, 1).base;
    assert!(excluded.coverage.complete);
    assert_eq!(excluded.coverage.eligible_files, 1);
    assert_eq!(excluded.coverage.excluded_files_or_directories, 6);
    assert_eq!(
        excluded
            .coverage
            .excluded
            .iter()
            .map(|item| (item.path.as_str(), item.reason))
            .collect::<Vec<_>>(),
        [
            ("excluded", "excluded_path"),
            ("legacy/back%5Cslash.cpp", "excluded_path"),
            ("legacy/colon:name.hpp", "excluded_path"),
            ("legacy/link%FF.hpp", "symbolic_link"),
            ("legacy/link:asset.txt", "symbolic_link"),
            ("legacy/raw%FF.cpp", "excluded_path"),
        ],
    );

    #[cfg(not(unix))]
    {
        assert_eq!(comparison.base.coverage.skipped_files, 3);
        assert_eq!(
            comparison.base.coverage.skipped_bytes,
            3 * BRANCH.len() as u64
        );
        assert_eq!(comparison.base.coverage.analyzed_files, 1);
        assert!(!comparison.base.coverage.complete);
        assert_eq!(
            comparison.base.summary.skip_reasons["unsupported_git_path"],
            3
        );
        let paths: Vec<_> = comparison
            .base
            .coverage
            .issues
            .iter()
            .map(|issue| {
                assert_eq!(issue.reason, "unsupported_git_path");
                issue.path.as_str()
            })
            .collect();
        assert_eq!(
            paths,
            [
                "legacy/back%5Cslash.cpp",
                "legacy/colon:name.hpp",
                "legacy/raw%FF.cpp"
            ]
        );
        assert_eq!(comparison.base.summary.exit_code, 0);
    }
    #[cfg(unix)]
    {
        assert!(comparison.base.coverage.complete);
        assert_eq!(comparison.base.findings.len(), 4);
    }

    let selection = [PathBuf::from("valid.cpp")];
    let selected = run(root, revision.trim(), &selection, &settings, 1);
    assert!(selected.base.coverage.complete);
    assert_eq!(selected.base.summary.exit_code, 0);
    assert_eq!(selected.base.coverage.eligible_files, 1);
}

#[test]
fn earlier_historical_header_never_falls_through_to_later_include_root() {
    let repo = TempDir::new().unwrap();
    let root = repo.path();
    git(root, &["init", "--template="]);
    write_files(
        root,
        &[
            ("caller.cpp", CALLER.as_bytes()),
            ("fallback/api.hpp", HEADER.as_bytes()),
        ],
    );
    git(root, &["add", "-A"]);
    git(root, &["commit", "-m", "current"]);
    let optional = HEADER.replacen(
        "std::expected<Value, Error> open",
        "std::optional<Value> open",
        1,
    );
    let object = String::from_utf8(git_with_input(
        root,
        &["hash-object", "-w", "--stdin"],
        optional.as_bytes(),
    ))
    .unwrap();
    let subtree = format!("100644 blob {}\tapi.hpp\0", object.trim());
    let subtree =
        String::from_utf8(git_with_input(root, &["mktree", "-z"], subtree.as_bytes())).unwrap();
    let mut tree = git(root, &["ls-tree", "-z", "HEAD"]);
    write!(tree, "040000 tree {}\tlegacy?\0", subtree.trim()).unwrap();
    let tree = String::from_utf8(git_with_input(root, &["mktree", "-z"], &tree)).unwrap();
    let revision =
        String::from_utf8(git(root, &["commit-tree", tree.trim(), "-m", "historical"])).unwrap();
    let settings = Settings::new(
        "[frontend]\ninclude_paths = ['legacy?', 'fallback']\ndefines = ['FEATURE=1']\n",
        "",
        Overrides {
            only: vec!["errors.lossy-conversion".into()],
            ..Overrides::default()
        },
    )
    .unwrap();

    for selection in [vec![], vec![PathBuf::from("caller.cpp")]] {
        let reports = run(root, revision.trim(), &selection, &settings, 1);
        assert!(reports.base.findings.is_empty());
        assert_eq!(reports.worktree.findings[0].path, "caller.cpp");
        #[cfg(not(unix))]
        {
            let issue = reports
                .base
                .coverage
                .issues
                .iter()
                .find(|issue| issue.path == "caller.cpp")
                .unwrap();
            assert_eq!(issue.reason, "unsupported_include");
            let site = issue.location.as_ref().unwrap();
            assert_eq!(site.path, "caller.cpp");
            assert_eq!(
                &CALLER[site.range.start_byte..site.range.end_byte],
                "<api.hpp>"
            );
        }
        #[cfg(unix)]
        assert!(reports
            .base
            .coverage
            .issues
            .iter()
            .all(|issue| issue.path != "caller.cpp"));
    }
}

#[test]
fn case_only_worktree_move_keeps_the_on_disk_spelling() {
    let repo = TempDir::new().unwrap();
    let root = repo.path();
    git(root, &["init", "--template="]);
    git(root, &["config", "core.ignorecase", "true"]);
    write_files(root, &[("main.cpp", BRANCH.as_bytes())]);
    git(root, &["add", "main.cpp"]);
    git(root, &["commit", "-m", "base"]);
    fs::rename(root.join("main.cpp"), root.join("temp.cpp")).unwrap();
    fs::rename(root.join("temp.cpp"), root.join("Main.cpp")).unwrap();
    let comparison = run(root, "HEAD", &[], &settings(), 1);
    assert_eq!(comparison.base.findings.len(), 1);
    assert_eq!(comparison.base.findings[0].path, "main.cpp");
    assert_eq!(comparison.worktree.findings.len(), 1);
    assert_eq!(comparison.worktree.findings[0].path, "Main.cpp");
    for path in ["main.cpp", "Main.cpp"] {
        let selected = run(root, "HEAD", &[PathBuf::from(path)], &settings(), 1);
        assert!(selected.base.coverage.complete);
        assert_eq!(selected.base.coverage.eligible_files, 1);
        assert_eq!(selected.base.findings[0].path, "main.cpp");
        assert!(selected.worktree.coverage.complete);
        assert_eq!(selected.worktree.coverage.eligible_files, 1);
        assert_eq!(selected.worktree.findings[0].path, "Main.cpp");
    }

    let blob = String::from_utf8(git(root, &["rev-parse", "HEAD:main.cpp"])).unwrap();
    let entries = format!(
        "100644 blob {0}\tMAIN.cpp\n100644 blob {0}\tmain.cpp\n",
        blob.trim()
    );
    let tree = String::from_utf8(git_with_input(root, &["mktree"], entries.as_bytes())).unwrap();
    let ambiguous =
        String::from_utf8(git(root, &["commit-tree", tree.trim(), "-m", "ambiguous"])).unwrap();
    let selected = run(
        root,
        ambiguous.trim(),
        &[PathBuf::from("Main.cpp")],
        &settings(),
        1,
    );
    assert!(selected.base.coverage.empty_scope);
    assert_eq!(selected.worktree.findings[0].path, "Main.cpp");

    // Some filesystems allow both alternate spellings to exist at once.
    if !root.join("MAIN.cpp").exists() {
        write_files(root, &[("MAIN.cpp", BRANCH.as_bytes())]);
        let selected = run(root, "HEAD", &[PathBuf::from("main.cpp")], &settings(), 1);
        assert_eq!(selected.base.findings[0].path, "main.cpp");
        assert!(selected.worktree.coverage.empty_scope);
        let selected = run(root, "HEAD", &[PathBuf::from("Main.cpp")], &settings(), 1);
        assert_eq!(selected.worktree.coverage.eligible_files, 1);
        assert_eq!(selected.worktree.findings[0].path, "Main.cpp");
    }
}

#[test]
fn nested_root_ignores_unavailable_sibling_trees() {
    let repo = TempDir::new().unwrap();
    let root = repo.path();
    git(root, &["init", "--template="]);
    write_files(
        root,
        &[
            ("project[/valid.cpp", BRANCH.as_bytes()),
            ("other/unrelated.cpp", b"int unrelated;"),
        ],
    );
    git(root, &["add", "-A"]);
    git(root, &["commit", "-m", "base"]);
    let object = String::from_utf8(git(root, &["rev-parse", "HEAD:other"])).unwrap();
    let (dir, file) = object.trim().split_at(2);
    fs::remove_file(root.join(".git/objects").join(dir).join(file)).unwrap();
    let comparison = run(&root.join("project["), "HEAD", &[], &settings(), 1);
    assert_eq!(comparison.base.findings[0].path, "valid.cpp");
    assert_eq!(comparison.worktree.findings[0].path, "valid.cpp");
    assert!(comparison.base.coverage.complete);
}

#[test]
fn missing_historical_subtree_blocks_only_affected_scope() {
    let repo = TempDir::new().unwrap();
    let root = repo.path();
    git(root, &["init", "--template="]);
    write_files(
        root,
        &[
            ("valid.cpp", BRANCH.as_bytes()),
            ("excluded/source.cpp", BRANCH.as_bytes()),
        ],
    );
    git(root, &["add", "-A"]);
    git(root, &["commit", "-m", "base"]);
    let object = String::from_utf8(git(root, &["rev-parse", "HEAD:excluded"])).unwrap();
    let (dir, file) = object.trim().split_at(2);
    fs::remove_file(root.join(".git/objects").join(dir).join(file)).unwrap();

    let excluded = run(root, "HEAD", &[], &settings(), 1);
    assert!(excluded.base.coverage.complete);
    assert_eq!(excluded.base.findings[0].path, "valid.cpp");
    assert_eq!(excluded.base.coverage.excluded[0].path, "excluded");
    let settings = Settings::new(
        "",
        "",
        Overrides {
            only: vec!["bug.branch-clone".into()],
            ..Overrides::default()
        },
    )
    .unwrap();
    let selected = run(root, "HEAD", &[PathBuf::from("valid.cpp")], &settings, 1);
    assert!(selected.base.coverage.complete);
    assert_eq!(selected.base.findings[0].path, "valid.cpp");
    let project = run(root, "HEAD", &[], &settings, 2);
    assert_eq!(project.base.summary.exit_code, 2);
    assert_eq!(project.base.findings[0].path, "valid.cpp");
    assert!(project
        .base
        .coverage
        .issues
        .iter()
        .any(|issue| { issue.path == "excluded" && issue.reason == "source_discovery_failed" }));
    assert!(project.worktree.coverage.complete);
    assert_eq!(project.worktree.findings.len(), 2);
}

#[test]
fn case_renamed_scan_root_retains_ignored_tracked_paths() {
    let repo = TempDir::new().unwrap();
    let root = repo.path();
    git(root, &["init", "--template="]);
    git(root, &["config", "core.ignorecase", "true"]);
    write_files(
        root,
        &[
            (".gitignore", b"valid.cpp\n"),
            ("project/valid.cpp", BRANCH.as_bytes()),
        ],
    );
    git(root, &["add", ".gitignore"]);
    git(root, &["add", "-f", "project/valid.cpp"]);
    git(root, &["commit", "-m", "base"]);
    fs::rename(root.join("project"), root.join("temp")).unwrap();
    fs::rename(root.join("temp"), root.join("Project")).unwrap();
    let comparison = run(&root.join("Project"), "HEAD", &[], &settings(), 1);
    for report in [&comparison.base, &comparison.worktree] {
        assert!(report.coverage.complete);
        assert_eq!(report.coverage.eligible_files, 1);
        assert_eq!(report.findings[0].path, "valid.cpp");
    }
    write_files(root, &[("outside.cpp", BRANCH.as_bytes())]);
    for path in ["project", "project/valid.cpp"] {
        let selected = run(root, "HEAD", &[PathBuf::from(path)], &settings(), 1);
        assert_eq!(selected.base.findings[0].path, "project/valid.cpp");
        assert!(selected.worktree.coverage.complete);
        assert_eq!(selected.worktree.coverage.eligible_files, 1);
        assert_eq!(selected.worktree.findings[0].path, "Project/valid.cpp");
    }
}

#[test]
fn missing_sparse_index_trees_preserve_readable_inputs() {
    let repo = TempDir::new().unwrap();
    let root = repo.path();
    git(root, &["init", "--template="]);
    write_files(
        root,
        &[
            (".gitignore", b"known.cpp\n"),
            ("kept/valid.cpp", BRANCH.as_bytes()),
            ("outside/good/known.cpp", BRANCH.as_bytes()),
            ("outside/broken/unknown.cpp", b"int base;"),
        ],
    );
    git(root, &["add", "-A"]);
    git(root, &["add", "-f", "outside/good/known.cpp"]);
    git(root, &["commit", "-m", "base"]);
    fs::write(root.join("outside/broken/unknown.cpp"), b"int changed;").unwrap();
    git(root, &["commit", "-am", "change sparse subtree"]);
    git(
        root,
        &["sparse-checkout", "set", "--cone", "--sparse-index", "kept"],
    );
    let sparse = String::from_utf8(git(root, &["ls-files", "--sparse"])).unwrap();
    assert!(sparse.lines().any(|path| path == "outside/"), "{sparse}");
    write_files(root, &[("outside/good/known.cpp", BRANCH.as_bytes())]);

    for (path, eligible) in [("outside/broken", 2), ("outside", 1)] {
        let revision = format!("HEAD:{path}");
        let object = String::from_utf8(git(root, &["rev-parse", &revision])).unwrap();
        let (directory, file) = object.trim().split_at(2);
        fs::remove_file(root.join(".git/objects").join(directory).join(file)).unwrap();

        let policy = settings();
        let comparison = run(root, "HEAD^", &[], &policy, 1);
        assert!(comparison.base.coverage.complete);
        assert_eq!(comparison.base.findings.len(), 2);
        assert_eq!(comparison.worktree.summary.exit_code, 2);
        assert_eq!(comparison.worktree.coverage.eligible_files, eligible);
        assert_eq!(comparison.worktree.findings.len(), eligible);
        assert_eq!(comparison.worktree.findings[0].path, "kept/valid.cpp");
        assert_eq!(comparison.worktree.coverage.issues.len(), 1);
        assert_eq!(comparison.worktree.coverage.issues[0].path, path);
        assert_eq!(
            comparison.worktree.coverage.issues[0].reason,
            "source_discovery_failed"
        );

        let selected = run(
            root,
            "HEAD^",
            &[PathBuf::from("kept/valid.cpp")],
            &policy,
            1,
        );
        assert!(selected.worktree.coverage.complete);
        assert_eq!(selected.worktree.findings[0].path, "kept/valid.cpp");
    }
}

#[test]
fn case_renamed_gitlink_stays_out_of_untracked_discovery() {
    let repo = TempDir::new().unwrap();
    let root = repo.path();
    git(root, &["init", "--template="]);
    git(root, &["config", "core.ignorecase", "true"]);
    write_files(root, &[("valid.cpp", BRANCH.as_bytes())]);
    git(root, &["add", "-A"]);
    git(root, &["commit", "-m", "base"]);
    let revision = String::from_utf8(git(root, &["rev-parse", "HEAD"])).unwrap();
    git(
        root,
        &[
            "update-index",
            "--add",
            "--cacheinfo",
            "160000",
            revision.trim(),
            "module",
        ],
    );
    write_files(root, &[("Module/child.cpp", BRANCH.as_bytes())]);
    let comparison = run(root, "HEAD", &[], &settings(), 1);
    assert!(comparison.worktree.coverage.complete);
    assert_eq!(comparison.worktree.coverage.eligible_files, 1);
    assert_eq!(comparison.worktree.findings[0].path, "valid.cpp");
    let snapshots = GitSnapshots::open(root, OsStr::new("HEAD")).unwrap();
    for path in ["Module", "Module/child.cpp"] {
        assert!(snapshots
            .worktree()
            .context_path(Path::new(path), &Exclusions::default(), &["cpp".into()])
            .unwrap()
            .is_none());
    }
    let selected = run(&root.join("Module"), "HEAD", &[], &settings(), 1);
    assert!(selected.worktree.coverage.empty_scope);
    assert!(selected.worktree.coverage.complete);

    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let dir = root.join("Module");
        let permissions = fs::metadata(&dir).unwrap().permissions();
        fs::set_permissions(&dir, fs::Permissions::from_mode(0o000)).unwrap();
        let policy = settings();
        let reports = scan_git_snapshots(root, OsStr::new("HEAD"), &[], &policy, 1);
        fs::set_permissions(&dir, permissions).unwrap();
        let reports = reports.unwrap_or_else(|report| panic!("{:?}", report.errors));
        assert!(
            reports.worktree.coverage.complete,
            "{:?}",
            reports.worktree.errors
        );
        assert_eq!(reports.worktree.findings[0].path, "valid.cpp");
    }
}

#[test]
fn relative_revision_paths_are_resolved_from_the_scan_root() {
    let repo = TempDir::new().unwrap();
    let root = repo.path();
    git(root, &["init", "--template="]);
    write_files(root, &[("src/valid.cpp", BRANCH.as_bytes())]);
    git(root, &["add", "-A"]);
    git(root, &["commit", "-m", "base"]);
    let revision = String::from_utf8(git(root, &["rev-parse", "HEAD"])).unwrap();
    let revision = revision.trim();
    git(
        root,
        &[
            "update-index",
            "--add",
            "--cacheinfo",
            "160000",
            revision,
            "src/module",
        ],
    );
    git(root, &["commit", "-m", "add reference to the base commit"]);

    let comparison = run(&root.join("src"), "HEAD:./module", &[], &settings(), 1);
    assert_eq!(comparison.snapshots.base().revision(), revision);
    assert_eq!(comparison.base.findings[0].path, "valid.cpp");
    let rejected = scan_git_snapshots(
        &root.join("src"),
        OsStr::new("HEAD:./module/"),
        &[],
        &settings(),
        1,
    )
    .err()
    .expect("a gitlink is not a tree directory");
    assert_eq!(rejected.summary.exit_code, 2);
    assert_eq!(rejected.errors[0].code, "git_snapshot_failed");

    git(root, &["config", "core.ignorecase", "true"]);
    fs::rename(root.join("src"), root.join("temp")).unwrap();
    fs::rename(root.join("temp"), root.join("Src")).unwrap();
    let git_lookup = git_with_input(
        &root.join("Src"),
        &["cat-file", "--batch-check"],
        b"HEAD:./module\nHEAD:src/module\n",
    );
    let git_lookup = String::from_utf8(git_lookup).unwrap();
    let (relative, tree_relative) = git_lookup.split_once('\n').unwrap();
    assert_eq!(relative, "HEAD:./module missing");
    assert!(tree_relative.starts_with(&format!("{revision} commit ")));
    let rejected = scan_git_snapshots(
        &root.join("Src"),
        OsStr::new("HEAD:./module"),
        &[],
        &settings(),
        1,
    )
    .err()
    .expect("revision expressions use Git's literal tree path semantics");
    assert_eq!(rejected.errors[0].code, "git_snapshot_failed");
    let comparison = run(&root.join("Src"), "HEAD:src/module", &[], &settings(), 1);
    assert_eq!(comparison.snapshots.base().revision(), revision);
    assert_eq!(comparison.base.findings[0].path, "valid.cpp");
}

#[test]
fn corrupt_index_preserves_base_and_nonignored_worktree_files() {
    let repo = TempDir::new().unwrap();
    let root = repo.path();
    git(root, &["init", "--template="]);
    write_files(
        root,
        &[
            (".gitignore", b"ignored.cpp\n"),
            ("valid.cpp", BRANCH.as_bytes()),
            ("ignored.cpp", BRANCH.as_bytes()),
        ],
    );
    git(root, &["add", "-A"]);
    git(root, &["add", "-f", "ignored.cpp"]);
    git(root, &["commit", "-m", "base"]);
    write_files(root, &[("new.cpp", BRANCH.as_bytes())]);
    let index = root.join(".git/index");
    let damaged = b"invalid index contents";
    fs::write(&index, damaged).unwrap();

    let comparison = run(root, "HEAD", &[], &settings(), 2);
    assert!(comparison.base.coverage.complete);
    assert_eq!(comparison.base.findings.len(), 2);
    assert_eq!(comparison.base.findings[0].path, "ignored.cpp");
    assert!(!comparison.worktree.coverage.complete);
    assert_eq!(comparison.worktree.summary.exit_code, 2);
    assert_eq!(comparison.worktree.errors.len(), 1);
    assert_eq!(
        comparison.worktree.errors[0].code,
        "source_discovery_failed"
    );
    assert!(comparison.worktree.errors[0].message.contains("Git index"));
    assert_eq!(comparison.worktree.findings.len(), 2);
    assert_eq!(comparison.worktree.findings[0].path, "new.cpp");
    assert_eq!(comparison.worktree.findings[1].path, "valid.cpp");
    let audit = review(root, &["--diff", "HEAD", "--only", "bug.branch-clone"], 2);
    assert_eq!(audit["coverage"]["issues"][0]["path"], ".");
    assert_eq!(audit["comparison"]["counts"]["unchanged"], 1);
    assert_eq!(audit["comparison"]["counts"]["resolved"], 0);
    assert_eq!(audit["comparison"]["counts"]["uncertain"], 1);
    assert_eq!(audit["findings"][0]["path"], "new.cpp");
    assert!(audit["comparison"]["groups"]
        .as_array()
        .unwrap()
        .iter()
        .any(|group| { group["path"] == "ignored.cpp" && group["state"] == "uncertain" }));
    assert_eq!(fs::read(index).unwrap(), damaged);
}

#[test]
fn partial_clone_preserves_readable_historical_blobs() {
    let fixture = TempDir::new().unwrap();
    let origin = fixture.path().join("origin");
    let root = fixture.path().join("partial");
    fs::create_dir(&origin).unwrap();
    git(&origin, &["init", "--template="]);
    write_files(
        &origin,
        &[
            ("available.cpp", BRANCH.as_bytes()),
            ("uncached.hpp", HEADER.as_bytes()),
        ],
    );
    git(&origin, &["add", "-A"]);
    git(&origin, &["commit", "-m", "base"]);
    git(&origin, &["config", "uploadpack.allowFilter", "true"]);
    git(
        fixture.path(),
        &[
            "-c",
            "protocol.file.allow=always",
            "clone",
            "--no-local",
            "--no-checkout",
            "--filter=blob:none",
            "origin",
            "partial",
        ],
    );
    write_files(&root, &[("available.cpp", BRANCH.as_bytes())]);
    git(&root, &["hash-object", "-w", "available.cpp"]);

    let comparison = run(&root, "HEAD", &[], &settings(), 1);
    assert_eq!(comparison.base.summary.exit_code, 2);
    assert_eq!(comparison.base.coverage.analyzed_files, 1);
    assert_eq!(comparison.base.coverage.skipped_files, 1);
    assert_eq!(comparison.base.coverage.issues[0].path, "uncached.hpp");
    assert_eq!(comparison.base.coverage.issues[0].reason, "read_failed");
    assert_eq!(comparison.base.findings[0].path, "available.cpp");
    assert_eq!(comparison.worktree.findings[0].path, "available.cpp");
}

#[test]
fn ignore_patterns_follow_git_case_configuration() {
    let repo = TempDir::new().unwrap();
    let root = repo.path();
    git(root, &["init", "--template="]);
    write_files(
        root,
        &[
            (".gitignore", b"Build/\n"),
            ("valid.cpp", BRANCH.as_bytes()),
        ],
    );
    git(root, &["add", "-A"]);
    git(root, &["commit", "-m", "base"]);
    write_files(root, &[("build/private.cpp", BRANCH.as_bytes())]);

    for (ignore_case, untracked) in [("true", &b""[..]), ("false", &b"build/private.cpp\0"[..])] {
        git(root, &["config", "core.ignorecase", ignore_case]);
        assert_eq!(
            git(root, &["ls-files", "--others", "--exclude-standard", "-z"]),
            untracked
        );
        let comparison = run(root, "HEAD", &[], &settings(), 1);
        assert!(comparison.worktree.coverage.complete);
        assert_eq!(
            comparison.worktree.coverage.eligible_files,
            if untracked.is_empty() { 1 } else { 2 }
        );
        assert_eq!(
            comparison.worktree.findings.last().unwrap().path,
            "valid.cpp"
        );
    }
}

#[test]
fn configured_global_ignore_keeps_tracked_files_and_excludes_untracked_files() {
    const FIXTURE: &str = "SLOPJEGER_TEST_GLOBAL_IGNORE";
    if let Some(root) = std::env::var_os(FIXTURE) {
        let comparison = run(Path::new(&root), "HEAD", &[], &settings(), 1);
        assert_eq!(comparison.worktree.coverage.eligible_files, 1);
        assert_eq!(comparison.worktree.findings[0].path, "tracked-ignore.cpp");
        return;
    }
    let fixture = TempDir::new().unwrap();
    let root = fixture.path().join("repo");
    fs::create_dir(&root).unwrap();
    git(&root, &["init", "--template="]);
    write_files(&root, &[("tracked-ignore.cpp", BRANCH.as_bytes())]);
    git(&root, &["add", "-f", "tracked-ignore.cpp"]);
    git(&root, &["commit", "-m", "base"]);
    write_files(&root, &[("new-ignore.cpp", BRANCH.as_bytes())]);
    write_files(fixture.path(), &[("ignore", b"*-ignore.cpp\n")]);
    let global = fixture.path().join("global.gitconfig");
    let ignore = fixture.path().join("ignore");
    git(
        &root,
        &[
            "config",
            "--file",
            global.to_str().unwrap(),
            "core.excludesFile",
            ignore.to_str().unwrap(),
        ],
    );

    let output = Command::new(std::env::current_exe().unwrap())
        .args([
            "--exact",
            "configured_global_ignore_keeps_tracked_files_and_excludes_untracked_files",
        ])
        .env(FIXTURE, &root)
        .env("GIT_CONFIG_GLOBAL", global)
        .env("GIT_INDEX_FILE", fixture.path().join("unrelated-index"))
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stdout)
    );
}

#[test]
fn snapshot_scans_run_with_an_empty_path() {
    const FIXTURE: &str = "SLOPJEGER_TEST_EMPTY_PATH";
    if let Some(root) = std::env::var_os(FIXTURE) {
        let comparison = run(Path::new(&root), "HEAD", &[], &settings(), 1);
        assert_eq!(comparison.base.findings[0].path, "valid.cpp");
        assert_eq!(comparison.worktree.findings[0].path, "valid.cpp");
        return;
    }
    let fixture = TempDir::new().unwrap();
    let root = fixture.path().join("repo");
    fs::create_dir(&root).unwrap();
    git(&root, &["init", "--template="]);
    write_files(&root, &[("valid.cpp", BRANCH.as_bytes())]);
    git(&root, &["add", "-A"]);
    git(&root, &["commit", "-m", "base"]);
    let output = Command::new(std::env::current_exe().unwrap())
        .args(["--exact", "snapshot_scans_run_with_an_empty_path"])
        .current_dir(fixture.path())
        .env(FIXTURE, &root)
        .env("PATH", "")
        .env("GIT_DIR", fixture.path().join("unrelated-git-dir"))
        .env("GIT_WORK_TREE", fixture.path().join("unrelated-worktree"))
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stdout)
    );
}

#[cfg(unix)]
#[test]
fn incomplete_worktree_discovery_reports_each_directory_once() {
    use std::os::unix::fs::PermissionsExt;
    let repo = TempDir::new().unwrap();
    let root = repo.path();
    git(root, &["init", "--template="]);
    write_files(
        root,
        &[
            ("valid.cpp", BRANCH.as_bytes()),
            ("tracked/known.cpp", BRANCH.as_bytes()),
        ],
    );
    git(root, &["add", "-A"]);
    git(root, &["commit", "-m", "base"]);
    write_files(root, &[("blocked/unknown.cpp", BRANCH.as_bytes())]);
    let dir = root.join("blocked");
    let permissions = fs::metadata(&dir).unwrap().permissions();
    let tracked = root.join("tracked");
    let tracked_permissions = fs::metadata(&tracked).unwrap().permissions();
    fs::set_permissions(&dir, fs::Permissions::from_mode(0o000)).unwrap();
    fs::set_permissions(&tracked, fs::Permissions::from_mode(0o000)).unwrap();
    let denied = fs::read_dir(&dir).is_err();
    let policy = settings();
    let reports = scan_git_snapshots(root, OsStr::new("HEAD"), &[], &policy, 1);
    let selected = scan_git_snapshots(
        root,
        OsStr::new("HEAD"),
        &[PathBuf::from("valid.cpp")],
        &policy,
        1,
    );
    fs::set_permissions(&dir, permissions).unwrap();
    fs::set_permissions(&tracked, tracked_permissions).unwrap();
    if denied {
        let reports = reports.unwrap_or_else(|report| panic!("{:?}", report.errors));
        assert!(reports.base.coverage.complete);
        assert!(!reports.worktree.coverage.complete);
        assert_eq!(reports.worktree.summary.exit_code, 2);
        assert_eq!(reports.worktree.findings[0].path, "valid.cpp");
        assert_eq!(
            reports.worktree.errors.len(),
            2,
            "{:?}",
            reports.worktree.errors
        );
        assert_eq!(reports.worktree.coverage.issues.len(), 2);
        for (index, path) in ["blocked", "tracked"].into_iter().enumerate() {
            let error = &reports.worktree.errors[index];
            let issue = &reports.worktree.coverage.issues[index];
            assert_eq!(error.code, "source_discovery_failed");
            assert!(error.message.starts_with(path));
            assert_eq!(issue.reason, "source_discovery_failed");
            assert_eq!(issue.path, path);
        }
        let selected = selected.unwrap_or_else(|report| panic!("{:?}", report.errors));
        assert!(selected.worktree.coverage.complete);
        assert_eq!(selected.worktree.summary.exit_code, 0);
        assert_eq!(selected.worktree.findings[0].path, "valid.cpp");
    }
}

#[cfg(unix)]
#[test]
fn unreadable_ignore_file_blocks_only_includes_it_could_shadow() {
    use std::os::unix::fs::PermissionsExt;
    let repo = TempDir::new().unwrap();
    let root = repo.path();
    git(root, &["init", "--template="]);
    write_files(
        root,
        &[
            ("caller.cpp", CALLER.as_bytes()),
            ("valid.cpp", BRANCH.as_bytes()),
            ("fallback/api.hpp", HEADER.as_bytes()),
        ],
    );
    git(root, &["add", "-A"]);
    git(root, &["commit", "-m", "base"]);
    let earlier = HEADER.replacen(
        "std::expected<Value, Error> open",
        "std::optional<Value> open",
        1,
    );
    write_files(
        root,
        &[
            ("first/api.hpp", earlier.as_bytes()),
            ("first/.gitignore", b"# local ignore rules\n"),
        ],
    );
    let options = || Overrides {
        only: vec!["errors.lossy-conversion".into()],
        ..Overrides::default()
    };
    let config = "[frontend]\ninclude_paths = ['first', 'fallback']\ndefines = ['FEATURE=1']\n";
    let policy = Settings::new(config, "", options()).unwrap();
    let excluded = Settings::new(config, "first/**", options()).unwrap();
    let ignore = root.join("first/.gitignore");
    let permissions = fs::metadata(&ignore).unwrap().permissions();
    fs::set_permissions(&ignore, fs::Permissions::from_mode(0o000)).unwrap();
    let denied = fs::read(&ignore).is_err();
    let caller = [PathBuf::from("caller.cpp")];
    let full = scan_git_snapshots(root, OsStr::new("HEAD"), &[], &policy, 1);
    let selected = scan_git_snapshots(root, OsStr::new("HEAD"), &caller, &policy, 1);
    let excluded = scan_git_snapshots(root, OsStr::new("HEAD"), &caller, &excluded, 1);
    fs::set_permissions(&ignore, permissions).unwrap();
    if denied {
        for result in [full, selected] {
            let reports = result.unwrap_or_else(|report| panic!("{:?}", report.errors));
            let worktree = reports.worktree;
            assert_eq!(worktree.summary.exit_code, 2);
            assert!(worktree.findings.is_empty());
            let gap = worktree
                .coverage
                .issues
                .iter()
                .find(|issue| issue.reason == "include_read_failed")
                .unwrap();
            let location = gap.location.as_ref().unwrap();
            assert_eq!(location.path, "caller.cpp");
            assert_eq!(
                &CALLER[location.range.start_byte..location.range.end_byte],
                "<api.hpp>"
            );
        }
        let excluded = excluded.unwrap_or_else(|report| panic!("{:?}", report.errors));
        assert_eq!(excluded.worktree.summary.exit_code, 0);
        assert_eq!(
            excluded.worktree.findings[0].rule_id,
            "errors.lossy-conversion"
        );
    }
    let healthy = run(root, "HEAD", &caller, &policy, 1);
    assert!(healthy.worktree.coverage.complete);
    assert!(healthy.worktree.findings.is_empty());
}

#[cfg(unix)]
#[test]
fn discovery_gaps_invalidate_only_overlapping_convention_families() {
    use std::os::unix::fs::PermissionsExt;
    let repo = TempDir::new().unwrap();
    let root = repo.path();
    git(root, &["init", "--template="]);
    write_files(
        root,
        &[(
            "operations.cpp",
            include_bytes!("fixtures/project-conventions/operations.cpp"),
        )],
    );
    git(root, &["add", "-A"]);
    git(root, &["commit", "-m", "base"]);
    write_files(root, &[("blocked/storage/ops.cpp", BRANCH.as_bytes())]);
    let settings = |paths| {
        let config = include_str!("fixtures/project-conventions/.slopjeger.toml")
            .replace(r#"["*.cpp"]"#, paths);
        Settings::new(
            &config,
            "",
            Overrides {
                only: vec!["errors.inconsistent-strategy".into()],
                ..Overrides::default()
            },
        )
        .unwrap()
    };
    let unrelated = settings(r#"["operations.cpp"]"#);
    let overlapping = settings(r#"["operations.cpp", "blocked/*/ops.cpp"]"#);
    let dir = root.join("blocked");
    let permissions = fs::metadata(&dir).unwrap().permissions();
    fs::set_permissions(&dir, fs::Permissions::from_mode(0o000)).unwrap();
    let denied = fs::read_dir(&dir).is_err();
    let unrelated = scan_git_snapshots(root, OsStr::new("HEAD"), &[], &unrelated, 1);
    let overlapping = scan_git_snapshots(root, OsStr::new("HEAD"), &[], &overlapping, 1);
    fs::set_permissions(&dir, permissions).unwrap();
    if denied {
        let unrelated = unrelated.unwrap_or_else(|report| panic!("{:?}", report.errors));
        assert_eq!(unrelated.worktree.summary.exit_code, 2);
        assert!(!unrelated.worktree.project.as_ref().unwrap().complete);
        assert_eq!(unrelated.worktree.findings.len(), 2);
        let overlapping = overlapping.unwrap_or_else(|report| panic!("{:?}", report.errors));
        assert_eq!(overlapping.worktree.summary.exit_code, 2);
        assert!(overlapping.worktree.findings.is_empty());
    }
}

#[cfg(unix)]
#[test]
fn excluded_tracked_directory_requires_no_access_for_scoped_scan() {
    use std::os::unix::fs::PermissionsExt;
    let repo = TempDir::new().unwrap();
    let root = repo.path();
    git(root, &["init", "--template="]);
    git(root, &["config", "core.ignorecase", "true"]);
    write_files(
        root,
        &[
            ("valid.cpp", BRANCH.as_bytes()),
            ("excluded/private.cpp", BRANCH.as_bytes()),
        ],
    );
    git(root, &["add", "-A"]);
    git(root, &["commit", "-m", "base"]);
    let dir = root.join("excluded");
    let permissions = fs::metadata(&dir).unwrap().permissions();
    fs::set_permissions(&dir, fs::Permissions::from_mode(0o000)).unwrap();
    let reports = scan_git_snapshots(
        root,
        OsStr::new("HEAD"),
        &[PathBuf::from("valid.cpp")],
        &settings(),
        1,
    );
    fs::set_permissions(&dir, permissions).unwrap();
    let reports = reports.unwrap_or_else(|report| panic!("{:?}", report.errors));
    assert!(reports.base.coverage.complete);
    assert!(reports.worktree.coverage.complete);
    assert_eq!(reports.worktree.findings[0].path, "valid.cpp");
}

#[cfg(unix)]
#[test]
fn raw_git_paths_keep_original_names_and_skip_links() {
    use std::ffi::OsString;
    use std::os::unix::ffi::OsStringExt;
    use std::os::unix::fs::symlink;

    let repo = TempDir::new().unwrap();
    let root = repo.path();
    git(root, &["init", "--template="]);
    let filename = OsString::from_vec(b"-raw\xff\t\n%.cpp".to_vec());
    fs::write(root.join(&filename), BRANCH).unwrap();
    symlink(&filename, root.join("link.cpp")).unwrap();
    git(root, &["add", "-A"]);
    git(root, &["commit", "-m", "base"]);
    let comparison = run(root, "HEAD", &[], &settings(), 1);
    for report in [&comparison.base, &comparison.worktree] {
        assert_eq!(report.findings.len(), 1);
        assert_eq!(report.findings[0].path, "-raw%FF\t\n%25.cpp");
        assert_eq!(report.coverage.excluded[0].path, "link.cpp");
        assert_eq!(report.coverage.excluded[0].reason, "symbolic_link");
    }
}

fn review(root: &Path, args: &[&str], status: i32) -> serde_json::Value {
    review_format(root, args, status, "json")
}

fn review_format(root: &Path, args: &[&str], status: i32, format: &str) -> serde_json::Value {
    let output = Command::new(env!("CARGO_BIN_EXE_slopjeger"))
        .current_dir(root)
        .env("PATH", "")
        .args(["check", "--format", format])
        .args(args)
        .output()
        .unwrap();
    assert_eq!(
        output.status.code(),
        Some(status),
        "{}\n{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    assert!(output.stderr.is_empty());
    serde_json::from_slice(&output.stdout).unwrap()
}

fn assert_site_bytes(site: &serde_json::Value, root: &Path, bytes: &[u8]) {
    let path = site["path"].as_str().unwrap();
    assert_range_bytes(site, &fs::read(root.join(path)).unwrap(), bytes);
}

fn assert_range_bytes(site: &serde_json::Value, source: &[u8], bytes: &[u8]) {
    let range = &site["range"];
    let start = range["start_byte"].as_u64().unwrap() as usize;
    let end = range["end_byte"].as_u64().unwrap() as usize;
    assert_eq!(&source[start..end], bytes);
}

#[test]
fn review_resolves_external_headers_on_both_sides() {
    let repo = TempDir::new().unwrap();
    let sdk = TempDir::new().unwrap();
    let root = repo.path();
    fs::write(sdk.path().join("api"), HEADER).unwrap();
    git(root, &["init", "--template="]);
    write_files(
        root,
        &[
            (".slopjeger.toml", CONFIG.as_bytes()),
            ("main.cpp", b"#include <api>\n"),
        ],
    );
    git(root, &["add", "."]);
    git(root, &["commit", "-m", "Base"]);
    let current = CALLER.replace("<api.hpp>", "<api>");
    fs::write(root.join("main.cpp"), &current).unwrap();

    let report = review(
        root,
        &[
            "--diff",
            "HEAD",
            "--only=errors.lossy-conversion",
            "--external-include-path",
            sdk.path().to_str().unwrap(),
        ],
        0,
    );
    assert_eq!(report["comparison"]["base_coverage"]["eligible_files"], 1);
    assert_eq!(report["comparison"]["base_coverage"]["complete"], true);
    assert_eq!(report["coverage"]["eligible_files"], 1);
    assert_eq!(report["coverage"]["complete"], true);
    assert_eq!(report["comparison"]["counts"]["introduced"], 1);
    let finding = &report["findings"][0];
    assert_site_bytes(finding, root, b"return std::nullopt;");
    let declaration = finding["related_locations"]
        .as_array()
        .unwrap()
        .iter()
        .find(|site| site["role"] == "selected_declaration")
        .unwrap();
    assert_eq!(declaration["path"], "@external:/0/api");
    assert_range_bytes(
        declaration,
        HEADER.as_bytes(),
        b"std::expected<Value, Error> open(Path const&, int = 0);",
    );
}

#[test]
fn review_replays_source_policy_and_header_changes() {
    let repo = TempDir::new().unwrap();
    let root = repo.path();
    git(root, &["init", "--template="]);
    let config = CONFIG.replace("FEATURE=1", "FEATURE=0");
    assert_ne!(config, CONFIG);
    let caller = CALLER.replace('\n', "\r\n");
    let suppressed = BRANCH.replace(
        "    if",
        "    // slopjeger-ignore-next-line[bug.branch-clone]: reviewed\n    if",
    );
    let revised_header = HEADER.replace(
        "std::optional<Value> open",
        "std::expected<Value, Error> open",
    );
    write_files(
        root,
        &[
            (".slopjeger.toml", CONFIG.as_bytes()),
            ("caller.cpp", caller.as_bytes()),
            ("include/api.hpp", HEADER.as_bytes()),
            ("stable.cpp", BRANCH.as_bytes()),
            ("deleted.cpp", BRANCH.as_bytes()),
            ("old.cpp", BRANCH.as_bytes()),
            ("edited.cpp", BRANCH.as_bytes()),
            ("suppressed.cpp", BRANCH.as_bytes()),
            ("was-suppressed.cpp", suppressed.as_bytes()),
            ("control.cpp", b"int control() { return 1; }\n"),
        ],
    );
    git(root, &["add", "-A"]);
    git(root, &["commit", "-m", "base"]);

    let args = [
        "--diff",
        "HEAD",
        "--only",
        "bug.branch-clone,errors.lossy-conversion",
    ];
    write_files(
        root,
        &[
            (".slopjeger.toml", config.as_bytes()),
            (".slopjegerignore", b"ignored/**\n"),
        ],
    );
    let policy_only = review(root, &args, 0);
    assert_eq!(
        policy_only["comparison"]["changed_policy"],
        serde_json::json!([".slopjeger.toml", ".slopjegerignore"])
    );
    assert_eq!(
        policy_only["comparison"]["counts"],
        serde_json::json!({
            "introduced": 0, "unchanged": 5, "resolved": 0, "uncertain": 0,
            "suppressed": 1, "baselined": 0, "stale": 0,
        })
    );

    let reformatted = format!(
        "// insert a comment\n{}",
        BRANCH.replace("if (retry)", "if( retry )")
    );
    let edited_move = format!("{BRANCH}\nint other() {{ return 5; }}\n");
    write_files(
        root,
        &[
            (".slopjeger.toml", config.as_bytes()),
            ("stable.cpp", reformatted.as_bytes()),
            ("moved %λ.cpp", BRANCH.as_bytes()),
            ("edited.cpp", edited_move.as_bytes()),
            ("deleted.cpp", b"int removed() { return 2; }\n"),
            ("was-suppressed.cpp", BRANCH.as_bytes()),
            ("suppressed.cpp", suppressed.as_bytes()),
            (".slopjegerignore", b"ignored/**\n"),
            ("ignored/not-reviewed.cpp", BRANCH.as_bytes()),
        ],
    );
    fs::remove_file(root.join("old.cpp")).unwrap();
    let initial = review(root, &args, 0);
    assert_eq!(
        initial["comparison"]["counts"],
        serde_json::json!({
            "introduced": 0, "unchanged": 4, "resolved": 1, "uncertain": 0,
            "suppressed": 1, "baselined": 0, "stale": 0,
        })
    );
    assert_eq!(
        initial["comparison"]["changed_policy"],
        serde_json::json!([".slopjeger.toml", ".slopjegerignore"])
    );
    assert_eq!(initial["summary"]["findings"], 0);

    git(root, &["add", "-A"]);
    git(root, &["commit", "-m", "formatting and policy"]);
    fs::rename(root.join("edited.cpp"), root.join("new edited.cpp")).unwrap();
    fs::write(
        root.join("new edited.cpp"),
        format!("{edited_move}\nint another() {{ return 6; }}\n"),
    )
    .unwrap();
    fs::write(root.join("include/api.hpp"), &revised_header).unwrap();
    let compared = review(root, &args, 0);
    assert_eq!(
        compared,
        review(
            root,
            &[
                "--diff",
                "HEAD",
                "--only",
                "bug.branch-clone,errors.lossy-conversion",
                "--workers",
                "4",
            ],
            0
        )
    );
    assert_eq!(
        compared["comparison"]["counts"]["introduced"], 1,
        "{compared:#}"
    );
    assert_eq!(compared["comparison"]["counts"]["unchanged"], 4);
    let finding = &compared["findings"][0];
    assert_eq!(finding["rule_id"], "errors.lossy-conversion");
    assert_eq!(finding["path"], "caller.cpp");
    assert_site_bytes(finding, root, b"return std::nullopt;");
    let related = finding["related_locations"].as_array().unwrap();
    let declaration = related
        .iter()
        .find(|site| site["role"] == "selected_declaration")
        .unwrap();
    assert_eq!(declaration["path"], "include/api.hpp");
    assert_site_bytes(
        declaration,
        root,
        b"std::expected<Value, Error> open(Path const&, int = 0);",
    );
    let replacement = related
        .iter()
        .find(|site| site["role"] == "macro_replacement")
        .unwrap();
    assert_eq!(replacement["path"], "include/api.hpp");
    assert_site_bytes(replacement, root, b"io::open(x)");
    assert_eq!(
        fs::read(root.join("caller.cpp")).unwrap(),
        caller.as_bytes()
    );
    assert_eq!(
        review(root, &["--diff", "missing-base"], 2)["errors"][0]["code"],
        "git_snapshot_failed"
    );
    git(root, &["add", "-A"]);
    git(root, &["commit", "-m", "change selected declaration"]);
    fs::write(
        root.join("include/api.hpp"),
        revised_header.replace("io::open(x)", "io :: open ( x )"),
    )
    .unwrap();
    let formatted_macro = review(root, &args, 0);
    assert_eq!(formatted_macro["comparison"]["counts"]["introduced"], 0);
    assert_eq!(formatted_macro["comparison"]["counts"]["unchanged"], 5);
    assert_eq!(formatted_macro["comparison"]["counts"]["uncertain"], 0);
    fs::remove_file(root.join("stable.cpp")).unwrap();
    let deleted = review(
        root,
        &["stable.cpp", "--diff", "HEAD", "--only", "bug.branch-clone"],
        0,
    );
    assert_eq!(deleted["comparison"]["counts"]["resolved"], 1);
    assert_eq!(deleted["coverage"]["scope"], "selection");
}

#[test]
fn review_leaves_competing_moves_and_unlocated_extra_occurrences_advisory() {
    let repo = TempDir::new().unwrap();
    let root = repo.path();
    git(root, &["init", "--template="]);
    let duplicate = |count| {
        format!(
            "void check(bool yes) {{\n{}\n}}\n",
            "if (yes) { work(); } else { work(); }\n".repeat(count)
        )
    };
    write_files(
        root,
        &[
            ("old.cpp", BRANCH.as_bytes()),
            ("duplicate.cpp", duplicate(2).as_bytes()),
            ("lost.cpp", BRANCH.replace("compute", "lost").as_bytes()),
            ("untouched.cpp", b"void ok() {}\n"),
        ],
    );
    git(root, &["add", "-A"]);
    git(root, &["commit", "-m", "base"]);
    fs::remove_file(root.join("old.cpp")).unwrap();
    write_files(
        root,
        &[
            ("move-a.cpp", BRANCH.as_bytes()),
            ("move-b.cpp", BRANCH.as_bytes()),
            ("duplicate.cpp", duplicate(3).as_bytes()),
            ("lost.cpp", b"\x80"),
            (
                "introduced.cpp",
                BRANCH.replace("compute", "introduced").as_bytes(),
            ),
        ],
    );
    let report = review(root, &["--diff", "HEAD", "--only", "bug.branch-clone"], 0);
    assert_eq!(report["comparison"]["counts"]["introduced"], 1);
    assert_eq!(report["comparison"]["counts"]["resolved"], 0);
    assert_eq!(report["comparison"]["counts"]["uncertain"], 7);
    assert_eq!(report["summary"]["blocking_findings"], 0);
    let duplicate = report["comparison"]["groups"]
        .as_array()
        .unwrap()
        .iter()
        .find(|group| group["current"][0]["path"] == "duplicate.cpp")
        .unwrap();
    assert_eq!(duplicate["state"], "uncertain");
    assert_eq!(duplicate["previous_count"], 2);
    assert_eq!(duplicate["excess_current"], 1);
    assert_eq!(duplicate["current"].as_array().unwrap().len(), 3);
    assert_eq!(report["coverage"]["issues"][0]["reason"], "invalid_utf8");
}

#[test]
fn baseline_keeps_unmatched_recovered_findings_uncertain() {
    let repo = TempDir::new().unwrap();
    let root = repo.path();
    write_files(root, &[("main.cpp", b"int quiet() { return 0; }\n")]);
    let rule = "bug.invalidated-iterator";
    review(
        root,
        &["--write-baseline", "review.json", "--only", rule],
        0,
    );
    let source = b"#include <deque>\nint stale(std::deque<int>& d) {\n  auto it = d.begin();\n  d.push_back(1);\n  return *it;\n}\n";
    write_files(root, &[("main.cpp", source)]);
    let report = review(root, &["--baseline", "review.json", "--only", rule], 0);
    assert_eq!(report["comparison"]["counts"]["introduced"], 0);
    assert_eq!(report["comparison"]["counts"]["uncertain"], 1);
    let finding = &report["findings"][0];
    assert_eq!(finding["confidence"], "low");
    assert_site_bytes(finding, root, b"*it");
}

#[test]
fn baseline_records_counts_and_rejects_incompatible_or_malformed_input() {
    let repo = TempDir::new().unwrap();
    let root = repo.path();
    write_files(
        root,
        &[
            ("existing.cpp", BRANCH.as_bytes()),
            ("stale.cpp", BRANCH.replace("compute", "stale").as_bytes()),
        ],
    );
    let only = "bug.branch-clone";
    let record = ["--write-baseline", "review.json", "--only", only];
    let apply = ["--baseline", "review.json", "--only", only];
    assert_eq!(review(root, &record, 0)["mode"], "baseline_write");
    let original = fs::read(root.join("review.json")).unwrap();
    assert_eq!(
        review(root, &apply, 0)["comparison"]["counts"]["baselined"],
        2
    );
    fs::write(
        root.join("existing.cpp"),
        format!("// formatting\n{}", BRANCH.replace("retry)", "retry )")),
    )
    .unwrap();
    fs::remove_file(root.join("stale.cpp")).unwrap();
    fs::write(root.join("copy.cpp"), BRANCH).unwrap();
    let report = review(root, &apply, 0);
    let golden: serde_json::Value =
        serde_json::from_str(include_str!("fixtures/golden/baseline-review.json")).unwrap();
    assert_eq!(report, golden);
    assert_eq!(report["comparison"]["counts"]["baselined"], 1);
    assert_eq!(report["comparison"]["counts"]["introduced"], 1);
    assert_eq!(report["comparison"]["counts"]["stale"], 1);
    assert_eq!(report["findings"][0]["path"], "copy.cpp");
    assert_eq!(fs::read(root.join("review.json")).unwrap(), original);

    fs::rename(root.join("existing.cpp"), root.join("review-move.cpp")).unwrap();
    let report = review(root, &apply, 0);
    assert_eq!(report["comparison"]["counts"]["baselined"], 0);
    assert_eq!(report["comparison"]["counts"]["uncertain"], 2);
    assert_eq!(report["comparison"]["counts"]["stale"], 2);

    for args in [
        vec!["--baseline", "review.json", "copy.cpp", "--only", only],
        vec![
            "--baseline",
            "review.json",
            "--profile",
            "minimal",
            "--only",
            only,
        ],
    ] {
        assert_eq!(
            review(root, &args, 2)["errors"][0]["code"],
            "invalid_baseline"
        );
    }
    assert_eq!(
        review(root, &["--baseline", "review.json", "--diff", "HEAD"], 2)["errors"][0]["code"],
        "invalid_request"
    );
    for (key, value) in [
        ("schema_version", serde_json::json!(2)),
        ("identity_version", serde_json::json!("1")),
        ("rules", serde_json::json!({"bug.branch-clone": 999})),
        (
            "occurrences",
            serde_json::json!([{
                "path": "../outside.cpp", "rule_id": only, "identity": "n/a",
                "evidence_paths": [], "start_byte": 9999999,
            }]),
        ),
    ] {
        let mut baseline: serde_json::Value = serde_json::from_slice(&original).unwrap();
        baseline[key] = value;
        fs::write(
            root.join("review.json"),
            serde_json::to_vec(&baseline).unwrap(),
        )
        .unwrap();
        assert_eq!(
            review(root, &apply, 2)["errors"][0]["code"],
            "invalid_baseline"
        );
    }
    fs::write(root.join("review.json"), b"{").unwrap();
    assert_eq!(
        review(root, &apply, 2)["errors"][0]["code"],
        "invalid_baseline"
    );
    review(root, &record, 0);
    let current = fs::read(root.join("review.json")).unwrap();
    fs::write(root.join("bad.cpp"), b"\x80").unwrap();
    assert_eq!(
        review(root, &record, 2)["errors"][0]["code"],
        "baseline_write_failed"
    );
    assert_eq!(fs::read(root.join("review.json")).unwrap(), current);
}

#[test]
fn baseline_write_preserves_the_destination_when_a_suppression_is_malformed() {
    let repo = TempDir::new().unwrap();
    let root = repo.path();
    let rule = "bug.branch-clone";
    fs::write(root.join("main.cpp"), BRANCH).unwrap();
    review(
        root,
        &["--write-baseline", "review.json", "--only", rule],
        0,
    );
    let original = fs::read(root.join("review.json")).unwrap();

    fs::write(
        root.join("another.cpp"),
        format!("// slopjeger-ignore-next-line[{rule}]:\n{BRANCH}"),
    )
    .unwrap();
    for destination in ["review.json", "new.json"] {
        let report = review(root, &["--write-baseline", destination, "--only", rule], 2);
        assert_eq!(report["errors"][0]["code"], "invalid_suppression");
        assert_eq!(report["coverage"]["partial_files"], 0);
        assert_eq!(report["coverage"]["skipped_files"], 0);
        assert_eq!(report["summary"]["findings"], 2);
    }
    assert_eq!(fs::read(root.join("review.json")).unwrap(), original);
    assert!(!root.join("new.json").exists());
}

#[test]
fn baseline_read_rejects_even_valid_json_over_the_byte_limit() {
    const LIMIT: usize = 16 * 1024 * 1024;
    let repo = TempDir::new().unwrap();
    let root = repo.path();
    let path = root.join("review.json");
    let rule = "bug.branch-clone";
    fs::write(root.join("main.cpp"), BRANCH).unwrap();
    review(
        root,
        &["--write-baseline", "review.json", "--only", rule],
        0,
    );

    let mut baseline = fs::read(&path).unwrap();
    baseline.resize(LIMIT, b' ');
    fs::write(&path, &baseline).unwrap();
    let apply = ["--baseline", "review.json", "--only", rule];
    assert_eq!(
        review(root, &apply, 0)["comparison"]["counts"]["baselined"],
        1
    );

    fs::OpenOptions::new()
        .append(true)
        .open(&path)
        .unwrap()
        .write_all(b" ")
        .unwrap();
    let report = review(root, &apply, 2);
    assert_eq!(report["errors"][0]["code"], "invalid_baseline");
    assert!(report["errors"][0]["message"]
        .as_str()
        .unwrap()
        .contains("byte limit"));
    assert_eq!(report["coverage"]["stages"]["raw_parse"], 0);
}

#[test]
fn baseline_keeps_repeated_sites_visible_when_the_extra_occurrence_is_ambiguous() {
    let repo = TempDir::new().unwrap();
    let root = repo.path();
    let write_duplicates = |count| {
        fs::write(
            root.join("main.cpp"),
            format!(
                "void check(bool yes) {{\n{}}}\n",
                "if (yes) { work(); } else { work(); }\n".repeat(count)
            ),
        )
        .unwrap();
    };
    write_duplicates(2);
    review(
        root,
        &[
            "--write-baseline",
            "review.json",
            "--only",
            "bug.branch-clone",
        ],
        0,
    );
    write_duplicates(3);
    let report = review(
        root,
        &["--baseline", "review.json", "--only", "bug.branch-clone"],
        0,
    );
    assert_eq!(report["summary"]["findings"], 3);
    assert_eq!(report["comparison"]["counts"]["baselined"], 0);
    assert_eq!(report["comparison"]["counts"]["uncertain"], 3);
    assert_eq!(report["comparison"]["groups"][0]["previous_count"], 2);
    assert_eq!(report["comparison"]["groups"][0]["excess_current"], 1);
}

#[test]
fn an_inserted_copy_cannot_take_the_originals_waiver() {
    let repo = TempDir::new().unwrap();
    let root = repo.path();
    let duplicate = "if (yes) { work(); } else { work(); }";
    git(root, &["init", "--template="]);
    let before = format!("void f(bool yes) {{\n    before();\n    {duplicate}\n    after();\n}}\n");
    fs::write(root.join("main.cpp"), &before).unwrap();
    git(root, &["add", "main.cpp"]);
    git(root, &["commit", "-m", "base"]);
    let rule = "bug.branch-clone";
    review(
        root,
        &["--write-baseline", "review.json", "--only", rule],
        0,
    );

    let inserted = format!(
        "    {duplicate}\n    after();\n    // slopjeger-ignore-next-line[{rule}]: original accepted\n"
    );
    fs::write(
        root.join("main.cpp"),
        before.replacen(
            &format!("    {duplicate}"),
            &format!("{inserted}    {duplicate}"),
            1,
        ),
    )
    .unwrap();
    for args in [
        ["--baseline", "review.json", "--only", rule],
        ["--diff", "HEAD", "--only", rule],
    ] {
        let report = review(root, &args, 0);
        assert_eq!(report["summary"]["findings"], 1);
        assert_eq!(report["summary"]["suppressed_findings"], 1);
        let finding = &report["findings"][0];
        assert_eq!(finding["range"]["start"]["line"], 3);
        assert_site_bytes(finding, root, duplicate.as_bytes());
        let group = &report["comparison"]["groups"][0];
        assert_eq!(group["state"], "uncertain");
        assert_eq!(group["previous_count"], 1);
        assert_eq!(group["excess_current"], 1);
        assert_eq!(group["current"][0]["suppressed"], false);
        assert_eq!(group["current"][1]["suppressed"], true);
    }
}

#[test]
fn a_resolved_include_target_changes_independently_of_unrelated_coverage() {
    let repo = TempDir::new().unwrap();
    let root = repo.path();
    git(root, &["init", "--template="]);
    let caller = b"#include <api.hpp>\nvoid run() {}\n";
    let header = b"void from_api();\n";
    write_files(
        root,
        &[
            (
                ".slopjeger.toml",
                br#"
[frontend]
include_paths = ["one", "two"]

[[architecture.components]]
name = "app"
paths = ["src/**"]

[[architecture.components]]
name = "api"
paths = ["one/**", "two/**"]

[[architecture.forbidden_edges]]
from = "app"
to = "api"
kinds = ["include"]
"#,
            ),
            ("src/main.cpp", caller),
            ("two/api.hpp", header),
            ("unrelated.cpp", b"\x80"),
        ],
    );
    git(root, &["add", "-A"]);
    git(root, &["commit", "-m", "base"]);
    let args = [
        "--diff",
        "HEAD",
        "--only",
        "architecture.forbidden-dependency",
    ];
    let same = review(root, &args, 0);
    assert_eq!(same["comparison"]["counts"]["unchanged"], 1);
    assert_eq!(same["summary"]["findings"], 0);

    write_files(root, &[("one/api.hpp", header)]);
    for selection in [vec![], vec!["src/main.cpp"]] {
        let report = review(
            root,
            &selection.into_iter().chain(args).collect::<Vec<_>>(),
            0,
        );
        assert_eq!(
            report["comparison"]["counts"]["introduced"], 1,
            "{report:#}"
        );
        assert_eq!(report["comparison"]["counts"]["resolved"], 1);
        assert_eq!(report["comparison"]["counts"]["uncertain"], 0);
        let finding = &report["findings"][0];
        assert_eq!(finding["path"], "src/main.cpp");
        assert_site_bytes(finding, root, b"<api.hpp>");
        assert_eq!(finding["related_locations"], serde_json::json!([]));
        assert_eq!(finding["evidence"][1], "Dependency target: one/api.hpp");
    }
    assert_eq!(fs::read(root.join("src/main.cpp")).unwrap(), caller);

    fs::remove_file(root.join("one/api.hpp")).unwrap();
    fs::write(
        root.join("src/main.cpp"),
        b"#include <api.hpp>\n#include <extra.hpp>\nvoid run() {}\n",
    )
    .unwrap();
    write_files(root, &[("two/extra.hpp", b"void extra();\n")]);
    let report = review(root, &args, 0);
    assert_eq!(report["comparison"]["counts"]["unchanged"], 1);
    assert_eq!(report["comparison"]["counts"]["introduced"], 1);
    assert_eq!(
        report["comparison"]["base_coverage"]["issues"][0]["path"],
        "unrelated.cpp"
    );
    assert_site_bytes(&report["findings"][0], root, b"<extra.hpp>");
}

#[test]
fn baseline_keeps_a_clone_uncertain_while_a_peer_is_unreadable() {
    let repo = TempDir::new().unwrap();
    let root = repo.path();
    write_files(
        root,
        &[
            ("a.cpp", include_bytes!("fixtures/project-clones/a.cpp")),
            ("b.cpp", include_bytes!("fixtures/project-clones/b.cpp")),
            (
                "call.hpp",
                include_bytes!("fixtures/project-clones/call.hpp"),
            ),
        ],
    );
    let rule = "design.duplicate-body";
    review(
        root,
        &["--write-baseline", "review.json", "--only", rule],
        0,
    );
    let args = ["--baseline", "review.json", "--only", rule];
    assert_eq!(
        review(root, &args, 0)["comparison"]["counts"]["baselined"],
        1
    );
    let baseline: serde_json::Value =
        serde_json::from_slice(&fs::read(root.join("review.json")).unwrap()).unwrap();
    assert_eq!(
        baseline["occurrences"][0]["evidence_paths"],
        serde_json::json!(["b.cpp"])
    );

    fs::write(root.join("b.cpp"), b"\x80").unwrap();
    let incomplete = review(root, &args, 0);
    assert_eq!(incomplete["comparison"]["counts"]["stale"], 0);
    assert_eq!(incomplete["comparison"]["counts"]["uncertain"], 1);
    assert_eq!(incomplete["comparison"]["groups"][0]["path"], "a.cpp");
    assert_eq!(incomplete["coverage"]["issues"][0]["path"], "b.cpp");

    fs::remove_file(root.join("b.cpp")).unwrap();
    let complete = review(root, &args, 0);
    assert_eq!(complete["comparison"]["counts"]["stale"], 1);
    assert_eq!(complete["comparison"]["counts"]["uncertain"], 0);
}

#[test]
fn diff_text_summarizes_historical_skips() {
    let repo = TempDir::new().unwrap();
    let root = repo.path();
    git(root, &["init", "--template="]);
    fs::write(root.join("historical.cpp"), b"\x80").unwrap();
    git(root, &["add", "historical.cpp"]);
    git(root, &["commit", "-m", "base"]);
    fs::remove_file(root.join("historical.cpp")).unwrap();
    let output = Command::new(env!("CARGO_BIN_EXE_slopjeger"))
        .current_dir(root)
        .env("PATH", "")
        .args(["check", "--diff", "HEAD", "--only", "bug.branch-clone"])
        .output()
        .unwrap();
    assert!(output.status.success());
    assert!(output.stderr.is_empty());
    let stdout = String::from_utf8(output.stdout).unwrap();
    assert!(
        stdout
            .lines()
            .any(|line| line == "Base coverage: 0 analyzed, 0 partial, 1 skipped"),
        "{stdout}"
    );
    assert!(!stdout.contains("historical.cpp"), "{stdout}");
}

#[test]
fn diff_compares_repeated_source_spelling_in_the_enclosing_function() {
    let repo = TempDir::new().unwrap();
    let root = repo.path();
    git(root, &["init", "--template="]);
    let mut base = BRANCH.to_owned();
    for index in 0..128 {
        base.push_str(&format!(
            "int f{index}(bool retry) {{ if (retry) {{ return 1; }} else {{ return 2; }} }}\n"
        ));
    }
    fs::write(root.join("main.cpp"), &base).unwrap();
    git(root, &["add", "main.cpp"]);
    git(root, &["commit", "-m", "base"]);
    fs::write(
        root.join("main.cpp"),
        base.replace("return 2;", "return 1;"),
    )
    .unwrap();
    let report = review(root, &["--diff", "HEAD", "--only", "bug.branch-clone"], 0);
    assert_eq!(report["comparison"]["counts"]["unchanged"], 1);
    assert_eq!(report["comparison"]["counts"]["introduced"], 128);
    assert_eq!(report["comparison"]["counts"]["uncertain"], 0);
}

#[test]
fn diff_introduces_a_finding_when_an_existing_overload_becomes_the_witness() {
    let repo = TempDir::new().unwrap();
    let root = repo.path();
    git(root, &["init", "--template="]);
    let caller = b"#include \"api.hpp\"\nvoid once(int x) { io::check(x); }\nvoid twice(int x) { io::check(x); io::check(x); }\nvoid clean_base(int x) { io::verify(x); }\n";
    let api = "#pragma once\n#define USE_SECOND 0\nnamespace io {\n#if USE_SECOND\n[[nodiscard]] int check(int, int = 0);\n[[nodiscard]] int verify(int, int = 0);\n#else\n[[nodiscard]] int check(int);\nint verify(int);\n#endif\n}\n";
    write_files(root, &[("caller.cpp", caller), ("api.hpp", api.as_bytes())]);
    git(root, &["add", "-A"]);
    git(root, &["commit", "-m", "base"]);
    let rule = "errors.ignored-result";
    let base = review(root, &["--only", rule], 0);
    assert_eq!(base["summary"]["findings"], 3);

    let changed = api.replace("USE_SECOND 0", "USE_SECOND 1");
    fs::write(root.join("api.hpp"), &changed).unwrap();
    assert_eq!(fs::read(root.join("caller.cpp")).unwrap(), caller);
    let report = review(root, &["--diff", "HEAD", "--only", rule], 0);
    assert_eq!(
        report["comparison"]["counts"],
        serde_json::json!({
            "introduced": 2, "unchanged": 0, "resolved": 3, "uncertain": 2,
            "suppressed": 0, "baselined": 0, "stale": 0,
        })
    );
    assert_eq!(report["summary"]["findings"], 4);
    for (index, declaration) in [
        (0, b"[[nodiscard]] int check(int, int = 0);".as_slice()),
        (3, b"[[nodiscard]] int verify(int, int = 0);".as_slice()),
    ] {
        let finding = &report["findings"][index];
        assert_eq!(finding["path"], "caller.cpp");
        let primary: &[u8] = if index == 0 {
            b"io::check(x)"
        } else {
            b"io::verify(x)"
        };
        assert_site_bytes(finding, root, primary);
        let witness = finding["related_locations"]
            .as_array()
            .unwrap()
            .iter()
            .find(|site| site["role"] == "selected_declaration")
            .unwrap();
        assert_eq!(witness["path"], "api.hpp");
        assert_site_bytes(witness, root, declaration);
        assert!(api
            .as_bytes()
            .windows(declaration.len())
            .any(|window| window == declaration));
    }

    fs::write(
        root.join("api.hpp"),
        format!("#include \"missing.hpp\"\n{api}"),
    )
    .unwrap();
    git(root, &["add", "api.hpp"]);
    git(root, &["commit", "-m", "base with a missing include"]);
    fs::write(root.join("api.hpp"), &changed).unwrap();
    let incomplete = review(root, &["--diff", "HEAD", "--only", rule], 0);
    assert_eq!(incomplete["comparison"]["counts"]["introduced"], 0);
    assert_eq!(incomplete["comparison"]["counts"]["resolved"], 0);
    assert_eq!(incomplete["comparison"]["counts"]["uncertain"], 7);
    assert_eq!(incomplete["summary"]["findings"], 4);
    assert!(incomplete["comparison"]["base_coverage"]["issues"]
        .as_array()
        .unwrap()
        .iter()
        .any(|issue| issue["path"] == "caller.cpp" && issue["reason"] == "missing_include"));
}

#[test]
fn diff_introduces_a_clone_group_with_a_different_existing_peer() {
    let repo = TempDir::new().unwrap();
    let root = repo.path();
    git(root, &["init", "--template="]);
    let body = "int FIRST(int x, int y) { int sum = x + y; sum = sum + y; return sum * 2; }";
    let primary = body.replace("FIRST", "alpha");
    let first = format!(
        "#include \"mode.hpp\"\n#if PICK_FIRST\n{}\n#endif\n",
        body.replace("FIRST", "beta")
    );
    let second_peer = body.replace("FIRST", "gamma");
    let second = format!("#include \"mode.hpp\"\n#if !PICK_FIRST\n{second_peer}\n#endif\n");
    write_files(
        root,
        &[
            ("a.cpp", primary.as_bytes()),
            ("b.cpp", first.as_bytes()),
            ("c.cpp", second.as_bytes()),
            ("mode.hpp", b"#define PICK_FIRST 1\n"),
        ],
    );
    git(root, &["add", "-A"]);
    git(root, &["commit", "-m", "base"]);
    let rule = "design.duplicate-body";
    let base = review(root, &["--only", rule], 0);
    assert_eq!(base["findings"][0]["related_locations"][0]["path"], "b.cpp");

    fs::write(root.join("mode.hpp"), "#define PICK_FIRST 0\n").unwrap();
    let report = review(root, &["--diff", "HEAD", "--only", rule], 0);
    assert_eq!(report["comparison"]["counts"]["introduced"], 1);
    assert_eq!(report["comparison"]["counts"]["resolved"], 1);
    let finding = &report["findings"][0];
    assert_eq!(finding["path"], "a.cpp");
    assert_site_bytes(finding, root, b"int alpha(int x, int y)");
    let peer = &finding["related_locations"][0];
    assert_eq!(peer["path"], "c.cpp");
    assert_eq!(peer["role"], "clone_member");
    assert_site_bytes(peer, root, b"int gamma(int x, int y)");
}

#[test]
fn project_history_reports_a_new_helper_with_a_committed_original() {
    let repo = TempDir::new().unwrap();
    let root = repo.path();
    git(root, &["init", "--template="]);
    let make = |name, factor| {
        format!(
        "int {name}(int x, int y) {{ int sum = x + y; sum = sum + y; return sum * {factor}; }}\n"
    )
    };
    let original = make("original", 2);
    write_files(root, &[("original.cpp", original.as_bytes())]);
    git(root, &["add", "-A"]);
    git(root, &["commit", "-m", "base"]);
    let rule = "design.duplicate-new-helper";

    write_files(
        root,
        &[
            (
                "original.cpp",
                format!("// Worktree line shift\n{original}").as_bytes(),
            ),
            ("clone.cpp", make("clone", 2).as_bytes()),
            ("peer_one.cpp", make("peer_one", 7).as_bytes()),
            ("peer_two.cpp", make("peer_two", 7).as_bytes()),
        ],
    );
    let report = review(root, &["--diff", "HEAD", "--only", rule], 0);
    assert_eq!(report["comparison"]["counts"]["introduced"], 1);
    assert_eq!(report["findings"].as_array().unwrap().len(), 1);
    let finding = &report["findings"][0];
    assert_eq!(finding["rule_id"], rule);
    assert_eq!(finding["blocking"], false);
    assert_eq!(finding["path"], "clone.cpp");
    assert_site_bytes(finding, root, b"int clone(int x, int y)");
    let original_site = &finding["base_locations"][0];
    assert_eq!(original_site["path"], "original.cpp");
    assert_eq!(original_site["role"], "original_helper");
    let before = git(root, &["show", "HEAD:original.cpp"]);
    assert_range_bytes(original_site, &before, b"int original(int x, int y)");
    let worktree_site = &finding["related_locations"][0];
    assert_eq!(worktree_site["path"], "original.cpp");
    assert_site_bytes(worktree_site, root, b"int original(int x, int y)");
    assert_ne!(worktree_site["range"], original_site["range"]);
    let output = Command::new(env!("CARGO_BIN_EXE_slopjeger"))
        .current_dir(root)
        .env("PATH", "")
        .args(["check", "--diff", "HEAD", "--only", rule])
        .output()
        .unwrap();
    assert!(output.status.success());
    let text = String::from_utf8(output.stdout).unwrap();
    let base_id = report["comparison"]["base_revision"].as_str().unwrap();
    assert!(text.contains(&format!("base original helper {base_id}:original.cpp:1:1")));
    let mut golden = report.clone();
    golden["comparison"]["base_revision"] = serde_json::Value::String("0".repeat(40));
    assert_eq!(
        golden,
        serde_json::from_str::<serde_json::Value>(include_str!(
            "fixtures/golden/project-history.json"
        ))
        .unwrap()
    );
    assert_eq!(
        review(
            root,
            &["--diff", "HEAD", "--only", rule, "--workers", "4"],
            0
        ),
        report
    );

    fs::write(
        root.join("clone.cpp"),
        format!(
            "// slopjeger-ignore-next-line[{rule}]: separate APIs\n{}",
            make("clone", 2)
        ),
    )
    .unwrap();
    let suppressed = review(root, &["--diff", "HEAD", "--only", rule], 0);
    assert_eq!(suppressed["comparison"]["counts"]["suppressed"], 1);
    assert_eq!(suppressed["suppressions"][0]["status"], "matched");
    assert!(suppressed["findings"].as_array().unwrap().is_empty());

    fs::write(root.join("clone.cpp"), make("clone", 2)).unwrap();
    fs::remove_file(root.join("original.cpp")).unwrap();
    let possible_rename = review(root, &["--diff", "HEAD", "--only", rule], 0);
    assert!(possible_rename["findings"].as_array().unwrap().is_empty());
    fs::write(root.join("original.cpp"), original).unwrap();
    write_files(root, &[("competing.cpp", make("clone", 2).as_bytes())]);
    let ambiguous = review(root, &["--diff", "HEAD", "--only", rule], 0);
    assert!(ambiguous["findings"].as_array().unwrap().is_empty());
    fs::remove_file(root.join("competing.cpp")).unwrap();
    write_files(root, &[("unreadable.cpp", &[0xff])]);
    let incomplete = review(root, &["--diff", "HEAD", "--only", rule], 0);
    assert!(!incomplete["coverage"]["complete"].as_bool().unwrap());
    assert!(incomplete["findings"].as_array().unwrap().is_empty());

    for args in [
        vec!["--only", rule],
        vec!["--only", rule, "--write-baseline", "baseline.json"],
        vec!["--only", rule, "--baseline", "baseline.json"],
    ] {
        let failed = review(root, &args, 2);
        assert_eq!(failed["errors"][0]["code"], "invalid_request");
    }
    assert!(!root.join("baseline.json").exists());
}

#[test]
fn project_history_matches_test_coverage_against_raw_paths() {
    let cases = [(
        PathBuf::from("case%fixture.cpp"),
        "case%25fixture.cpp",
        "case%fixture.cpp",
    )];
    #[cfg(unix)]
    let cases = {
        use std::ffi::OsString;
        use std::os::unix::ffi::OsStringExt;
        cases.into_iter().chain([(
            PathBuf::from(OsString::from_vec(b"case\xfffixture.cpp".to_vec())),
            "case%FFfixture.cpp",
            "case*fixture.cpp",
        )])
    };
    for (native, display, pattern) in cases {
        let repo = TempDir::new().unwrap();
        let root = repo.path();
        git(root, &["init", "--template="]);
        let original =
            "int original(int x, int y) { int sum = x + y; sum = sum + y; return sum * 2; }\n";
        fs::write(root.join("original.cpp"), original).unwrap();
        fs::write(root.join(native), [0xff]).unwrap();
        git(root, &["add", "-A"]);
        git(root, &["commit", "-m", "base with an unreadable source"]);
        fs::write(
            root.join("clone.cpp"),
            original.replace("original", "clone"),
        )
        .unwrap();
        let args = ["--diff", "HEAD", "--only", "design.duplicate-new-helper"];

        let production = review(root, &args, 0);
        assert_eq!(production["coverage"]["issues"][0]["path"], display);
        assert_eq!(
            production["coverage"]["issues"][0]["reason"],
            "invalid_utf8"
        );
        assert!(production["findings"].as_array().unwrap().is_empty());

        fs::write(
            root.join(".slopjeger.toml"),
            format!("[scan]\ngtest_paths = [{pattern:?}]\n"),
        )
        .unwrap();
        let test = review(root, &args, 0);
        assert_eq!(test["coverage"]["issues"][0]["path"], display);
        assert_eq!(
            test["comparison"]["base_coverage"]["issues"][0]["path"],
            display
        );
        assert_eq!(test["comparison"]["counts"]["introduced"], 1);
        assert_eq!(test["findings"][0]["path"], "clone.cpp");
        assert_site_bytes(&test["findings"][0], root, b"int clone(int x, int y)");
    }
}

#[test]
fn project_history_reports_drift_from_the_unmodified_base_cohort() {
    let repo = TempDir::new().unwrap();
    let root = repo.path();
    git(root, &["init", "--template="]);
    let rule = "errors.strategy-drift";
    let config = include_str!("fixtures/project-conventions/.slopjeger.toml")
        .replace(r#"["*.cpp"]"#, r#"["operations.cpp", "adapter.cpp"]"#);
    let source = include_str!("fixtures/project-conventions/operations.cpp").replace(
        "int outlier() { return 0; }",
        "std::expected<void, Error> outlier() { return {}; }",
    );
    write_files(
        root,
        &[
            (".slopjeger.toml", config.as_bytes()),
            ("operations.cpp", source.as_bytes()),
        ],
    );
    git(root, &["add", "-A"]);
    git(root, &["commit", "-m", "base"]);

    let changed = source.replace(
        "std::expected<void, Error> outlier() { return {}; }",
        "int outlier() { return 0; }",
    );
    write_files(
        root,
        &[
            ("operations.cpp", changed.as_bytes()),
            ("adapter.cpp", b"int adapter() { return 0; }"),
            ("outside.cpp", b"void broken("),
        ],
    );
    let report = review(root, &["--diff", "HEAD", "--only", rule], 0);
    assert_eq!(report["comparison"]["counts"]["introduced"], 1);
    assert_eq!(report["findings"].as_array().unwrap().len(), 1);
    assert!(!report["coverage"]["complete"].as_bool().unwrap());
    let finding = &report["findings"][0];
    assert_eq!(finding["rule_id"], rule);
    assert_eq!(finding["path"], "operations.cpp");
    assert_eq!(finding["blocking"], false);
    assert_site_bytes(finding, root, b"int outlier()");
    let before = git(root, &["show", "HEAD:operations.cpp"]);
    let prior = &finding["base_locations"][0];
    assert_eq!(prior["path"], "operations.cpp");
    assert_eq!(prior["role"], "previous_contract");
    assert_range_bytes(prior, &before, b"std::expected<void, Error> outlier()");
    let peer = &finding["base_locations"][1];
    assert_eq!(peer["path"], "operations.cpp");
    assert_eq!(peer["role"], "convention_peer");
    assert_range_bytes(peer, &before, b"std::expected<void, Error> fifth()");
    assert!(finding["evidence"][1]
        .as_str()
        .unwrap()
        .contains("5 of 6 known base peers"));

    let both = review(
        root,
        &[
            "--diff",
            "HEAD",
            "--only",
            rule,
            "--only",
            "errors.inconsistent-strategy",
        ],
        0,
    );
    let same_operation: Vec<_> = both["findings"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|site| site["path"] == finding["path"] && site["range"] == finding["range"])
        .collect();
    assert_eq!(same_operation.len(), 1);
    assert_eq!(same_operation[0]["rule_id"], rule);

    let changed_peer = changed.replace(
        "std::expected<void, Error> second() { return {}; }",
        "int second() { return 0; }",
    );
    fs::write(root.join("operations.cpp"), changed_peer).unwrap();
    let history = review(root, &["--diff", "HEAD", "--only", rule], 0);
    assert_eq!(history["findings"].as_array().unwrap().len(), 1);
    assert_eq!(history["findings"][0]["evidence"], finding["evidence"]);

    let mut ambiguous = changed;
    ambiguous.push_str("int outlier(int code) { return code; }\n");
    fs::write(root.join("operations.cpp"), ambiguous).unwrap();
    let report = review(root, &["--diff", "HEAD", "--only", rule], 0);
    assert!(report["findings"].as_array().unwrap().is_empty());

    fs::write(
        root.join("operations.cpp"),
        source.replace(
            "std::expected<void, Error> outlier() { return {}; }",
            "\nstd::expected<void, Error> outlier() { return {}; }",
        ),
    )
    .unwrap();
    let report = review(root, &["--diff", "HEAD", "--only", rule], 0);
    assert!(report["findings"].as_array().unwrap().is_empty());

    let migration = source
        .lines()
        .map(|line| {
            if ["first", "second", "third", "fourth", "fifth", "outlier"]
                .iter()
                .any(|name| line.starts_with(&format!("std::expected<void, Error> {name}() {{")))
            {
                line.replace("std::expected<void, Error>", "std::optional<int>")
            } else {
                line.to_owned()
            }
        })
        .filter(|line| line != "std::expected<void, Error> first();")
        .collect::<Vec<_>>()
        .join("\n");
    fs::write(
        root.join("operations.cpp"),
        format!("namespace std {{ template<class T> struct optional {{}}; }}\n{migration}\n"),
    )
    .unwrap();
    let migrated = review(
        root,
        &[
            "--diff",
            "HEAD",
            "--only",
            rule,
            "--only",
            "errors.inconsistent-strategy",
        ],
        0,
    );
    assert_eq!(migrated["project"]["cohorts"][0]["carriers"]["optional"], 6);
    assert!(migrated["findings"]
        .as_array()
        .unwrap()
        .iter()
        .all(|finding| finding["rule_id"] != rule));

    let base_without_outlier =
        source.replace("std::expected<void, Error> outlier() { return {}; }\n", "");
    fs::write(root.join("operations.cpp"), base_without_outlier).unwrap();
    git(root, &["add", "operations.cpp"]);
    git(root, &["commit", "-m", "base without outlier"]);
    fs::write(
        root.join("operations.cpp"),
        source.replace(
            "std::expected<void, Error> outlier() { return {}; }",
            "int outlier() { return 0; }",
        ),
    )
    .unwrap();
    let added = review(root, &["--diff", "HEAD", "--only", rule], 0);
    assert_eq!(added["comparison"]["counts"]["introduced"], 1);
    assert_eq!(
        added["findings"][0]["base_locations"][0]["role"],
        "convention_peer"
    );
}

#[test]
fn project_history_uses_the_edge_that_expands_a_component_cycle() {
    let repo = TempDir::new().unwrap();
    let root = repo.path();
    git(root, &["init", "--template="]);
    let config = br#"
[architecture]
cycle_kinds = ["include"]
adapters = ["b/adapter.cpp"]

[[architecture.components]]
name = "a"
paths = ["a/**"]
[[architecture.components]]
name = "b"
paths = ["b/**"]
[[architecture.components]]
name = "c"
paths = ["c/**"]
"#;
    write_files(
        root,
        &[
            (".slopjeger.toml", config),
            ("a/api.hpp", b"void a_api();\n"),
            ("b/api.hpp", b"void b_api();\n"),
            ("c/api.hpp", b"void c_api();\n"),
            ("a/a.cpp", b"#include \"../b/api.hpp\"\n"),
            ("b/b.cpp", b"#include \"../a/api.hpp\"\n"),
            ("c/c.cpp", b"#include \"../a/api.hpp\"\n"),
        ],
    );
    git(root, &["add", "-A"]);
    git(root, &["commit", "-m", "base"]);

    let rule = "architecture.new-component-cycle";
    write_files(root, &[("b/adapter.cpp", b"#include \"../c/api.hpp\"\n")]);
    let allowed = review(root, &["--diff", "HEAD", "--only", rule], 0);
    assert!(allowed["findings"].as_array().unwrap().is_empty());
    assert_eq!(allowed["project"]["cycles"].as_array().unwrap().len(), 1);

    write_files(
        root,
        &[(
            "b/b.cpp",
            b"#include \"../a/api.hpp\"\r\n#include \"../c/api.hpp\"\r\n",
        )],
    );
    let report = review(root, &["--diff", "HEAD", "--only", rule], 0);
    assert_eq!(report["comparison"]["counts"]["introduced"], 1);
    assert_eq!(report["findings"].as_array().unwrap().len(), 1);
    let finding = &report["findings"][0];
    assert_eq!(finding["rule_id"], rule);
    assert_eq!(finding["path"], "b/b.cpp");
    assert_site_bytes(finding, root, b"\"../c/api.hpp\"");
    assert_eq!(finding["evidence"][0], "Component cycle: b -> c -> a -> b");
    let witness = finding["related_locations"].as_array().unwrap();
    assert_eq!(witness.len(), 2);
    assert_eq!(witness[0]["path"], "c/c.cpp");
    assert_eq!(witness[0]["role"], "cycle_edge");
    assert_site_bytes(&witness[0], root, b"\"../a/api.hpp\"");
    assert_eq!(witness[1]["path"], "a/a.cpp");
    assert_site_bytes(&witness[1], root, b"\"../b/api.hpp\"");
    assert_eq!(report["coverage"]["stages"]["git"], 1);

    let scoped = review(root, &["b/b.cpp", "--diff", "HEAD", "--only", rule], 0);
    assert!(scoped["findings"].as_array().unwrap().is_empty());
    assert_eq!(
        scoped["coverage"]["issues"][0]["reason"],
        "incomplete_project_scope"
    );
}

#[test]
fn project_history_cycles_require_compatible_supported_edges() {
    let repo = TempDir::new().unwrap();
    let root = repo.path();
    git(root, &["init", "--template="]);
    write_files(
        root,
        &[
            (
                ".slopjeger.toml",
                br#"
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
                b"#pragma once\n#if defined(PICK)\n#include \"b.hpp\"\n#endif\n",
            ),
            ("b.hpp", b"#pragma once\n"),
            ("first.cpp", b"#define PICK 1\n#include \"a.hpp\"\n"),
            ("second.cpp", b"#include \"b.hpp\"\n"),
            ("bad.cpp", b"void incomplete("),
        ],
    );
    git(root, &["add", "-A"]);
    git(root, &["commit", "-m", "base"]);
    let rule = "architecture.new-component-cycle";
    write_files(
        root,
        &[(
            "b.hpp",
            b"#pragma once\n#if !defined(PICK)\n#include \"a.hpp\"\n#endif\n",
        )],
    );
    let exclusive = review(root, &["--diff", "HEAD", "--only", rule], 0);
    assert!(exclusive["findings"].as_array().unwrap().is_empty());
    write_files(
        root,
        &[(
            "b.hpp",
            b"#pragma once\n#if defined(PICK)\n#include \"a.hpp\"\n#endif\n",
        )],
    );
    let compatible = review(root, &["--diff", "HEAD", "--only", rule], 0);
    assert_eq!(compatible["comparison"]["counts"]["introduced"], 1);
    assert_eq!(compatible["findings"][0]["path"], "b.hpp");
    assert_site_bytes(&compatible["findings"][0], root, b"\"a.hpp\"");
    assert_eq!(
        compatible["findings"][0]["evidence"][1],
        "Edges observed together in first.cpp."
    );
    let witness = &compatible["findings"][0]["related_locations"][0];
    assert_eq!(witness["path"], "a.hpp");
    assert_site_bytes(witness, root, b"\"b.hpp\"");
    assert!(!compatible["comparison"]["base_coverage"]["complete"]
        .as_bool()
        .unwrap());

    write_files(root, &[("b.hpp", format!("#pragma once\n#if defined(PICK)\n// slopjeger-ignore-next-line[{rule}]: intentional companion headers\n#include \"a.hpp\"\n#endif\n").as_bytes())]);
    let waived = review(root, &["--diff", "HEAD", "--only", rule], 0);
    assert_eq!(waived["comparison"]["counts"]["suppressed"], 1);
    assert_eq!(waived["suppressions"][0]["path"], "b.hpp");
    assert_eq!(waived["suppressions"][0]["status"], "matched");
    assert!(waived["findings"].as_array().unwrap().is_empty());

    write_files(root, &[("b.hpp", b"#pragma once\n#if defined(PICK)\n#include \"a.hpp\"\n#include \"absent.hpp\"\n#endif\n")]);
    let unsupported = review(root, &["--diff", "HEAD", "--only", rule], 0);
    assert!(unsupported["findings"].as_array().unwrap().is_empty());
    assert!(!unsupported["coverage"]["complete"].as_bool().unwrap());
}

#[test]
fn m3_review_reports_weakened_assertions_in_matched_tests() {
    let repo = TempDir::new().unwrap();
    let root = repo.path();
    git(root, &["init", "--template="]);
    let base = "#include <gtest/gtest.h>\r\nTEST(Api, Reads) {\r\n  read();\r\n  EXPECT_EQ(read(), 7);\r\n}\r\n";
    write_files(root, &[("original.cpp", base.as_bytes())]);
    git(root, &["add", "-A"]);
    git(root, &["commit", "-m", "base"]);
    let rule = "tests.assertion-regression";
    let args = ["--diff", "HEAD", "--only", rule];
    assert_eq!(
        review(root, &["--only", rule], 2)["errors"][0]["code"],
        "invalid_request"
    );

    let moved = "test space#é%.cpp";
    let reported_path = "test space#é%25.cpp";
    fs::rename(root.join("original.cpp"), root.join(moved)).unwrap();
    let clean = review(root, &args, 0);
    assert!(clean["findings"].as_array().unwrap().is_empty());
    assert_eq!(
        clean["comparison"]["counts"],
        serde_json::json!({
            "introduced": 0, "unchanged": 0, "resolved": 0, "uncertain": 0,
            "suppressed": 0, "baselined": 0, "stale": 0
        })
    );

    let after = base.replace("EXPECT_EQ(read(), 7)", "/* 😀 */ EXPECT_TRUE((true))");
    fs::write(root.join(moved), &after).unwrap();
    let json = review(root, &args, 0);
    let issue = &json["findings"][0];
    assert_eq!(issue["rule_id"], rule);
    assert_eq!(issue["path"], reported_path);
    assert_eq!(
        issue["range"]["start"],
        serde_json::json!({ "line": 4, "column": 11 })
    );
    assert_eq!(issue["blocking"], false);
    assert_range_bytes(issue, after.as_bytes(), b"EXPECT_TRUE((true))");
    let prior = &issue["base_locations"][0];
    assert_eq!(prior["role"], "previous_assertion");
    assert_eq!(prior["path"], "original.cpp");
    assert_range_bytes(
        prior,
        &git(root, &["show", "HEAD:original.cpp"]),
        b"EXPECT_EQ(read(), 7)",
    );
    assert_eq!(json["comparison"]["counts"]["introduced"], 1);
    assert_eq!(
        json,
        review(
            root,
            &["--diff", "HEAD", "--only", rule, "--workers", "4"],
            0
        )
    );

    let sarif = review_format(root, &args, 0, "sarif");
    let run = &sarif["runs"][0];
    let result = &run["results"][0];
    assert_eq!(run["columnKind"], "unicodeCodePoints");
    assert_eq!(
        run["invocations"][0]["exitCode"],
        json["summary"]["exit_code"]
    );
    assert_eq!(result["ruleId"], rule);
    assert_eq!(result["baselineState"], "new");
    assert_eq!(
        result["fingerprints"]["slopjegerRange/v1"],
        issue["fingerprint"]
    );
    assert_eq!(
        result["partialFingerprints"]["slopjegerComparison/v2"],
        json["comparison"]["groups"][0]["identity"]
    );
    let physical = &result["locations"][0]["physicalLocation"];
    assert_eq!(
        physical["artifactLocation"]["uri"],
        "test%20space%23%C3%A9%25.cpp"
    );
    assert_eq!(physical["artifactLocation"]["uriBaseId"], "%SRCROOT%");
    assert_eq!(physical["region"]["startColumn"], 11);
    assert_eq!(physical["region"]["endColumn"], 30);
    assert_eq!(
        physical["region"]["byteOffset"],
        issue["range"]["start_byte"]
    );
    assert_eq!(
        physical["region"]["byteLength"],
        b"EXPECT_TRUE((true))".len()
    );
    let revision = json["comparison"]["base_revision"].as_str().unwrap();
    let related = &result["relatedLocations"][0];
    assert_eq!(
        related["physicalLocation"]["artifactLocation"]["uri"],
        format!("git://base/{revision}/original.cpp")
    );
    assert_eq!(
        related["physicalLocation"]["region"]["byteOffset"],
        prior["range"]["start_byte"]
    );
    assert_eq!(related["properties"]["base_revision"], revision);
    assert!(related["physicalLocation"]["artifactLocation"]["uriBaseId"].is_null());
    let mut golden = sarif.clone();
    golden["runs"][0]["originalUriBaseIds"]["%SRCROOT%"]["uri"] = "file:///scan-root/".into();
    let normalized = serde_json::to_string(&golden)
        .unwrap()
        .replace(revision, &"0".repeat(40));
    assert_eq!(
        serde_json::from_str::<serde_json::Value>(&normalized).unwrap(),
        serde_json::from_str::<serde_json::Value>(include_str!(
            "fixtures/golden/sarif-review.sarif"
        ))
        .unwrap()
    );

    let both = review(
        root,
        &[
            "--diff",
            "HEAD",
            "--only",
            rule,
            "--only",
            "tests.trivial-assertion",
        ],
        0,
    );
    assert_eq!(both["findings"].as_array().unwrap().len(), 1);
    assert_eq!(both["findings"][0]["rule_id"], rule);
    let ident = &json["comparison"]["groups"][0]["identity"];
    fs::write(root.join(moved), format!("\r\n{after}")).unwrap();
    let shifted = review_format(root, &args, 0, "sarif");
    let shifted = &shifted["runs"][0]["results"][0];
    assert_eq!(
        shifted["partialFingerprints"]["slopjegerComparison/v2"],
        ident.as_str().unwrap()
    );
    assert_ne!(shifted["fingerprints"], result["fingerprints"]);

    let removed = base.replace("  EXPECT_EQ(read(), 7);\r\n", "");
    fs::write(root.join(moved), &removed).unwrap();
    let deleted = review(root, &args, 0);
    assert_eq!(deleted["comparison"]["counts"]["introduced"], 1);
    assert_range_bytes(
        &deleted["findings"][0],
        removed.as_bytes(),
        b"TEST(Api, Reads)",
    );

    for candidate in [
        base.replace("EXPECT_EQ(read(), 7)", "EXPECT_TRUE(read() == 7)"),
        base.replace("EXPECT_EQ(read(), 7)", "verify_read()"),
        base.replace(
            "EXPECT_EQ(read(), 7);",
            "\r\n#if CHECK\r\n  EXPECT_TRUE(true);\r\n#endif",
        ),
        base.replace("TEST(Api, Reads)", "TEST(Api, AnotherCase)")
            .replace("EXPECT_EQ(read(), 7)", "EXPECT_TRUE(true)"),
        format!("#define EXPECT_TRUE(v) my_assert(v)\r\n{after}"),
    ] {
        fs::write(root.join(moved), candidate).unwrap();
        assert!(review(root, &args, 0)["findings"]
            .as_array()
            .unwrap()
            .is_empty());
    }

    fs::write(root.join(moved), &after).unwrap();
    write_files(root, &[("competing.cpp", base.as_bytes())]);
    assert!(review(root, &args, 0)["findings"]
        .as_array()
        .unwrap()
        .is_empty());
}

#[test]
fn m3_review_audits_an_added_waiver_that_hides_a_finding() {
    let repo = TempDir::new().unwrap();
    let root = repo.path();
    git(root, &["init", "--template="]);
    let branch = "  if (flag) { run(); } else { run(); }\n";
    let opening = "void entry(bool flag) {\n";
    let waiver = "  // slopjeger-ignore-next-line[bug.branch-clone]: intentional here\n";
    let waived = format!("{opening}{waiver}{branch}}}\n");
    write_files(
        root,
        &[("source.cpp", format!("{opening}{branch}}}\n").as_bytes())],
    );
    git(root, &["add", "-A"]);
    git(root, &["commit", "-m", "base"]);
    let rule = "review.new-suppression";
    let args = [
        "--diff",
        "HEAD",
        "--only",
        rule,
        "--only",
        "bug.branch-clone",
    ];
    fs::write(root.join("source.cpp"), &waived).unwrap();
    let report = review(root, &args, 0);
    let finding = &report["findings"][0];
    assert_eq!(report["findings"].as_array().unwrap().len(), 1);
    assert_eq!(finding["rule_id"], rule);
    assert_eq!(finding["path"], "source.cpp");
    assert_site_bytes(finding, root, waiver.trim().as_bytes());
    let directive = &report["suppressions"][0];
    assert_eq!(directive["status"], "matched");
    assert_eq!(directive["range"], finding["range"]);
    assert_eq!(directive["matches"].as_array().unwrap().len(), 1);
    assert_eq!(
        report["comparison"]["counts"],
        serde_json::json!({
            "introduced": 1, "unchanged": 0, "resolved": 0, "uncertain": 0,
            "suppressed": 1, "baselined": 0, "stale": 0
        })
    );
    let groups = report["comparison"]["groups"].as_array().unwrap();
    assert!(groups
        .iter()
        .any(|group| group["rule_id"] == "bug.branch-clone"
            && group["current"][0]["fingerprint"] == directive["matches"][0]
            && group["current"][0]["suppressed"] == true));
    assert!(groups
        .iter()
        .any(|group| group["rule_id"] == rule && group["state"] == "introduced"));
    let sarif = review_format(root, &args, 0, "sarif");
    assert_eq!(
        sarif["runs"][0]["properties"]["suppressions"],
        report["suppressions"]
    );
    assert_eq!(
        sarif["runs"][0]["properties"]["comparison"],
        report["comparison"]
    );

    let review_waiver =
        "  // slopjeger-ignore-next-line[review.new-suppression]: approved review exception\n";
    fs::write(
        root.join("source.cpp"),
        format!("{opening}{review_waiver}{waiver}{branch}}}\n"),
    )
    .unwrap();
    let waived_review = review(root, &args, 0);
    assert_eq!(waived_review["comparison"]["counts"]["suppressed"], 2);
    assert_eq!(waived_review["findings"].as_array().unwrap().len(), 1);
    assert_site_bytes(
        &waived_review["findings"][0],
        root,
        review_waiver.trim().as_bytes(),
    );
    let review_directive = &waived_review["suppressions"][0];
    assert_eq!(review_directive["status"], "matched");
    assert!(waived_review["comparison"]["groups"]
        .as_array()
        .unwrap()
        .iter()
        .any(|group| group["rule_id"] == rule
            && group["current"][0]["suppressed"] == true
            && group["current"][0]["fingerprint"] == review_directive["matches"][0]));
    fs::write(root.join("source.cpp"), &waived).unwrap();

    git(root, &["add", "-A"]);
    git(root, &["commit", "-m", "adopt waiver"]);
    let wrapped = "  if (flag) {\n    run();\n  } else {\n    run();\n  }\n";
    for tail in ["", "void unrelated() {}\n"] {
        fs::write(
            root.join("source.cpp"),
            format!("{opening}{waiver}{wrapped}}}\n{tail}"),
        )
        .unwrap();
        let reformatted = review(root, &args, 0);
        assert_eq!(reformatted["suppressions"][0]["status"], "matched");
        assert!(reformatted["findings"].as_array().unwrap().is_empty());
    }
    fs::rename(root.join("source.cpp"), root.join("renamed.cpp")).unwrap();
    fs::write(
        root.join("renamed.cpp"),
        format!("// Move down a line\n{waived}"),
    )
    .unwrap();
    assert!(review(root, &args, 0)["findings"]
        .as_array()
        .unwrap()
        .is_empty());

    git(root, &["add", "-A"]);
    git(root, &["commit", "-m", "move the existing waiver"]);
    fs::write(
        root.join("renamed.cpp"),
        format!("{opening}{waiver}{branch}{waiver}{branch}}}\n"),
    )
    .unwrap();
    let repeated = review(root, &args, 0);
    let review_group = repeated["comparison"]["groups"]
        .as_array()
        .unwrap()
        .iter()
        .find(|group| group["rule_id"] == rule)
        .unwrap();
    assert_eq!(review_group["state"], "uncertain");
    assert_eq!(review_group["excess_current"], 1);
    assert_eq!(review_group["current"].as_array().unwrap().len(), 2);

    fs::write(
        root.join("renamed.cpp"),
        format!(
            "{opening}{branch}}}\nconst char* text = \"{}\";\n",
            waiver.trim()
        ),
    )
    .unwrap();
    let removed = review(root, &args, 0);
    assert!(removed["findings"]
        .as_array()
        .unwrap()
        .iter()
        .all(|finding| finding["rule_id"] != rule));

    fs::write(
        root.join("renamed.cpp"),
        format!("{opening}{waiver}{branch}{branch}}}\n"),
    )
    .unwrap();
    git(root, &["add", "-A"]);
    git(
        root,
        &[
            "commit",
            "-m",
            "waive the first of two identical statements",
        ],
    );
    fs::write(
        root.join("renamed.cpp"),
        format!("{opening}{branch}{waiver}{branch}}}\n"),
    )
    .unwrap();
    let retargeted = review(root, &["--diff", "HEAD", "--only", rule], 0);
    assert_eq!(retargeted["comparison"]["counts"]["introduced"], 1);
    assert_eq!(retargeted["findings"][0]["range"]["start"]["line"], 3);
}

#[test]
fn m3_review_keeps_sarif_exit_and_failure_details_in_sync_with_json() {
    let repo = TempDir::new().unwrap();
    let root = repo.path();
    git(root, &["init", "--template="]);
    write_files(root, &[("main.cpp", BRANCH.as_bytes())]);
    git(root, &["add", "-A"]);
    git(root, &["commit", "-m", "base"]);
    fs::write(root.join("truncated.cpp"), "void truncated(").unwrap();

    for args in [&["--diff", "invalid-revision"][..], &["--workers", "0"][..]] {
        let json = review(root, args, 2);
        let sarif = review_format(root, args, 2, "sarif");
        let run = &sarif["runs"][0];
        assert_eq!(
            run["invocations"][0]["exitCode"],
            json["summary"]["exit_code"]
        );
        assert_eq!(run["invocations"][0]["executionSuccessful"], false);
        assert_eq!(run["properties"]["coverage"], json["coverage"]);
        assert_eq!(
            run["invocations"][0]["toolExecutionNotifications"][0]["descriptor"]["id"],
            json["errors"][0]["code"]
        );
    }
    let args = ["--diff", "HEAD"];
    let json = review(root, &args, 0);
    let sarif = review_format(root, &args, 0, "sarif");
    assert_eq!(json["coverage"]["partial_files"], 1);
    assert_eq!(json["errors"], serde_json::json!([]));
    assert_eq!(sarif["runs"][0]["properties"]["coverage"], json["coverage"]);
    let invocation = &sarif["runs"][0]["invocations"][0];
    assert_eq!(invocation["executionSuccessful"], true);
    assert!(invocation["toolExecutionNotifications"].is_null());

    let failure = review_format(root, &["--only", "unknown.rule"], 2, "sarif");
    assert_eq!(
        failure,
        serde_json::from_str::<serde_json::Value>(include_str!(
            "fixtures/golden/sarif-failure.sarif"
        ))
        .unwrap()
    );

    let source = "\u{feff}void f(bool flag) { /* 🦀 */ if (flag) g(); else g(); }\r\n";
    fs::write(root.join("main.cpp"), source).unwrap();
    let args = ["main.cpp", "--only", "bug.branch-clone"];
    let json = review(root, &args, 0);
    let sarif = review_format(root, &args, 0, "sarif");
    let finding = &json["findings"][0];
    let region = &sarif["runs"][0]["results"][0]["locations"][0]["physicalLocation"]["region"];
    let start = source.find("if (").unwrap();
    assert_eq!(region["byteOffset"], start);
    assert_eq!(region["startColumn"], source[..start].chars().count());
    assert_eq!(
        finding["range"]["start"]["column"],
        source[..start].chars().count() + 1
    );
}

#[test]
fn m3_review_abstains_when_either_cross_file_counterpart_was_skipped() {
    let repo = TempDir::new().unwrap();
    let root = repo.path();
    git(root, &["init", "--template="]);
    let original = "#include <gtest/gtest.h>\nTEST(Api, Reads) { EXPECT_EQ(read(), 7); }\n";
    let weakened = original.replace("EXPECT_EQ(read(), 7)", "EXPECT_TRUE(true)");
    let padding = format!("// {}\n", "a".repeat(512));
    write_files(root, &[("a.cpp", original.as_bytes())]);
    git(root, &["add", "-A"]);
    git(root, &["commit", "-m", "base test"]);
    let args = [
        "--diff",
        "HEAD",
        "--only",
        "tests.assertion-regression",
        "--max-file-bytes",
        "256",
    ];

    write_files(
        root,
        &[
            ("a.cpp", format!("{padding}{original}").as_bytes()),
            ("b.cpp", weakened.as_bytes()),
        ],
    );
    let report = review(root, &args, 0);
    assert_eq!(report["coverage"]["issues"][0]["path"], "a.cpp");
    assert_eq!(report["coverage"]["issues"][0]["reason"], "file_byte_limit");
    assert_eq!(report["comparison"]["counts"]["introduced"], 0);
    assert!(report["findings"].as_array().unwrap().is_empty());

    write_files(
        root,
        &[
            ("a.cpp", original.as_bytes()),
            ("b.cpp", format!("{padding}{weakened}").as_bytes()),
        ],
    );
    git(root, &["add", "-A"]);
    git(root, &["commit", "-m", "base with skipped candidate"]);
    fs::remove_file(root.join("a.cpp")).unwrap();
    fs::write(root.join("b.cpp"), weakened).unwrap();
    let report = review(root, &args, 0);
    assert_eq!(
        report["comparison"]["base_coverage"]["issues"][0]["path"],
        "b.cpp"
    );
    assert_eq!(
        report["comparison"]["base_coverage"]["issues"][0]["reason"],
        "file_byte_limit"
    );
    assert_eq!(report["comparison"]["counts"]["introduced"], 0);
    assert!(report["findings"].as_array().unwrap().is_empty());
}

#[test]
fn m3_review_checks_partial_coverage_in_both_matched_test_files() {
    for destination in ["a.cpp", "b.cpp"] {
        let repo = TempDir::new().unwrap();
        let root = repo.path();
        git(root, &["init", "--template="]);
        let original = "#include <gtest/gtest.h>\nTEST(Api, Reads) { EXPECT_EQ(read(), 7); }\n";
        let weakened = original.replace("EXPECT_EQ(read(), 7)", "EXPECT_TRUE(true)");
        let conditional = "#if 1\nvoid candidate() {}\n#endif\n";
        let args = ["--diff", "HEAD", "--only", "tests.assertion-regression"];
        write_files(root, &[("a.cpp", original.as_bytes())]);
        git(root, &["add", "-A"]);
        git(root, &["commit", "-m", "base test"]);
        if destination != "a.cpp" {
            fs::remove_file(root.join("a.cpp")).unwrap();
        }
        write_files(
            root,
            &[
                (destination, weakened.as_bytes()),
                ("unrelated.cpp", conditional.as_bytes()),
            ],
        );

        let complete = review(root, &args, 0);
        assert_eq!(complete["comparison"]["counts"]["introduced"], 1);
        assert_eq!(complete["coverage"]["issues"][0]["path"], "unrelated.cpp");
        assert_eq!(complete["findings"][0]["path"], destination);
        assert_site_bytes(&complete["findings"][0], root, b"EXPECT_TRUE(true)");

        fs::write(root.join(destination), format!("{weakened}{conditional}")).unwrap();
        let partial = review(root, &args, 0);
        assert_eq!(partial["coverage"]["issues"][0]["path"], destination);
        assert_eq!(
            partial["coverage"]["issues"][0]["reason"],
            "conditional_source"
        );
        assert_eq!(partial["coverage"]["skipped_files"], 0);
        assert_eq!(partial["comparison"]["counts"]["introduced"], 0);
        assert!(partial["findings"].as_array().unwrap().is_empty());

        fs::remove_file(root.join(destination)).unwrap();
        fs::remove_file(root.join("unrelated.cpp")).unwrap();
        write_files(
            root,
            &[("a.cpp", format!("{original}{conditional}").as_bytes())],
        );
        git(root, &["add", "-A"]);
        git(root, &["commit", "-m", "partially covered base test"]);
        if destination != "a.cpp" {
            fs::remove_file(root.join("a.cpp")).unwrap();
        }
        write_files(root, &[(destination, weakened.as_bytes())]);
        let partial = review(root, &args, 0);
        let base = &partial["comparison"]["base_coverage"];
        assert_eq!(base["issues"][0]["path"], "a.cpp");
        assert_eq!(base["issues"][0]["reason"], "conditional_source");
        assert_eq!(base["skipped_files"], 0);
        assert_eq!(partial["comparison"]["counts"]["introduced"], 0);
        assert!(partial["findings"].as_array().unwrap().is_empty());
    }
}

#[test]
fn m3_review_keeps_unpaired_waivers_uncertain_with_incomplete_base_coverage() {
    let target = "void entry(bool flag) {\n  if (flag) { run(); } else { run(); }\n}\n";
    let waiver = "// slopjeger-ignore-next-line[bug.branch-clone]: intentional here";
    let waived = target.replace("  if", &format!("  {waiver}\n  if"));
    let args = [
        "--diff",
        "HEAD",
        "--only",
        "review.new-suppression",
        "--max-file-bytes",
        "256",
    ];
    for (base, reason) in [
        (
            format!("// {}\n{waived}", "a".repeat(512)),
            "file_byte_limit",
        ),
        (
            format!(
                "{}#if 1\nvoid candidate() {{}}\n#endif\n",
                target.replace("entry", "alternative")
            ),
            "conditional_source",
        ),
    ] {
        let repo = TempDir::new().unwrap();
        let root = repo.path();
        git(root, &["init", "--template="]);
        write_files(
            root,
            &[
                ("a.cpp", base.as_bytes()),
                ("paired.cpp", target.as_bytes()),
            ],
        );
        git(root, &["add", "-A"]);
        git(root, &["commit", "-m", "base with incomplete coverage"]);
        fs::remove_file(root.join("a.cpp")).unwrap();
        write_files(
            root,
            &[
                ("b.cpp", waived.as_bytes()),
                ("paired.cpp", waived.as_bytes()),
            ],
        );

        let report = review(root, &args, 0);
        let audit = &report["comparison"];
        assert_eq!(audit["base_coverage"]["issues"][0]["path"], "a.cpp");
        assert_eq!(audit["base_coverage"]["issues"][0]["reason"], reason);
        assert_eq!(audit["counts"]["introduced"], 1);
        assert_eq!(audit["counts"]["uncertain"], 1);
        let groups = audit["groups"].as_array().unwrap();
        assert_eq!(groups.len(), 2);
        assert_eq!(groups[0]["path"], "b.cpp");
        assert_eq!(groups[0]["state"], "uncertain");
        assert_eq!(groups[1]["path"], "paired.cpp");
        assert_eq!(groups[1]["state"], "introduced");
        assert_site_bytes(&groups[0]["current"][0], root, waiver.as_bytes());
    }
}

#[test]
fn m3_review_keeps_semantic_only_production_coverage_complete() {
    let repo = TempDir::new().unwrap();
    let root = repo.path();
    git(root, &["init", "--template="]);
    write_files(
        root,
        &[
            (".slopjeger.toml", b"[scan]\ngtest_paths = [\"tests/**\"]\n"),
            (
                "main.cpp",
                b"#if 1\n[[nodiscard]] int read();\nvoid use() { read(); }\n#endif\n",
            ),
            (
                "tests/suite.cpp",
                b"TEST(Api, Reads) { EXPECT_TRUE(read()); }\n",
            ),
        ],
    );
    git(root, &["add", "-A"]);
    git(root, &["commit", "-m", "base"]);
    let now = b"TEST(Api, Reads) { EXPECT_TRUE(true); }\n";
    write_files(root, &[("tests/suite.cpp", now)]);
    let report = review(
        root,
        &[
            "--diff",
            "HEAD",
            "--only",
            "tests.assertion-regression,errors.ignored-result",
        ],
        0,
    );
    assert_eq!(report["coverage"]["complete"], true);
    assert_eq!(report["coverage"]["stages"]["preprocessing"], 2);
    assert_eq!(report["coverage"]["stages"]["raw_parse"], 1);
    assert_eq!(report["comparison"]["counts"]["unchanged"], 1);
    assert_eq!(report["comparison"]["counts"]["introduced"], 1);
    assert_eq!(report["findings"][0]["path"], "tests/suite.cpp");
    assert_range_bytes(&report["findings"][0], now, b"EXPECT_TRUE(true)");
}

#[test]
fn sarif_resolves_worktree_locations_from_an_explicit_scan_root() {
    let repo = TempDir::new().unwrap();
    let root = repo.path();
    write_files(
        root,
        &[
            ("main.cpp", b"void same_name_in_cwd() {}\n"),
            ("nested # %/main.cpp", BRANCH.as_bytes()),
        ],
    );
    let report = review_format(
        root,
        &["--root", "nested # %", "--only", "bug.branch-clone"],
        0,
        "sarif",
    );
    let run = &report["runs"][0];
    let base = run["originalUriBaseIds"]["%SRCROOT%"]["uri"]
        .as_str()
        .unwrap();
    assert!(
        base.starts_with("file://") && base.ends_with("/nested%20%23%20%25/"),
        "{base}"
    );
    let result = &run["results"][0];
    let artifact =
        |location: &serde_json::Value| location["physicalLocation"]["artifactLocation"].clone();
    let expected = serde_json::json!({ "uri": "main.cpp", "uriBaseId": "%SRCROOT%" });
    assert_eq!(artifact(&result["locations"][0]), expected);
    for location in result["relatedLocations"].as_array().unwrap() {
        assert_eq!(artifact(location), expected);
    }
}
