"""Run advisory holdout and revision scans on Linux with Python 3.11+, Git and GNU time."""

import argparse
from collections import Counter
import hashlib
import json
import math
import os
from pathlib import Path, PurePosixPath
import shutil
import statistics
import subprocess
import tempfile
import time
import tomllib


def env_without_git_overrides():
    return {
        key: value for key, value in os.environ.items() if not key.startswith("GIT_")
    }


def materialize(repo, revision, roots, suffixes, destination, excluded=None):
    git = ["git", "--no-replace-objects", "--literal-pathspecs", "-C", repo]
    env = {**env_without_git_overrides(), "GIT_NO_LAZY_FETCH": "1"}
    tree = subprocess.check_output(
        git + ["ls-tree", "-rz", revision, "--", *roots], env=env
    )
    files = []
    for entry in tree.split(b"\0")[:-1]:
        meta, name = entry.split(b"\t", 1)
        mode, _, oid = meta.decode("ascii").split()
        path = PurePosixPath(name.decode("utf-8"))
        if mode not in ("100644", "100755") or path.suffix not in suffixes:
            continue
        if excluded and str(path).startswith(excluded):
            continue
        if (
            path.is_absolute()
            or ".." in path.parts
            or not any(path.is_relative_to(root) for root in roots)
        ):
            raise ValueError(f"invalid corpus path: {path}")
        data = subprocess.check_output(git + ["cat-file", "blob", oid], env=env)
        target = destination / path
        target.parent.mkdir(parents=True, exist_ok=True)
        target.write_bytes(data)
        files.append(
            {
                "path": str(path),
                "blob": oid,
                "bytes": len(data),
                "lines": data.count(b"\n")
                + int(bool(data) and not data.endswith(b"\n")),
            }
        )
    if not files:
        raise ValueError(f"empty corpus for {revision}")
    return files


def measure(command, rss, runs):
    timer = shutil.which("time")
    if timer is None:
        raise FileNotFoundError("GNU time executable was not found on PATH")
    timed = [Path(timer).absolute(), "-f", "%M", "-o", rss, *command]
    env = {**env_without_git_overrides(), "PATH": ""}
    expected = subprocess.check_output(timed, env=env)
    samples = []
    peak = 0
    for _ in range(runs):
        start = time.perf_counter_ns()
        output = subprocess.check_output(timed, env=env)
        samples.append((time.perf_counter_ns() - start) / 1e6)
        if output != expected:
            raise ValueError(f"unstable report for {command}")
        peak = max(peak, int(rss.read_text()))
    return expected, {
        "median_ms": statistics.median(samples),
        "p95_ms": sorted(samples)[math.ceil(runs * 0.95) - 1],
        "peak_rss_kib": peak,
    }


def save_scan(output, name, raw, timings, report, expected_rules):
    rules = report["active_config"]["rules"]
    if set(rules) != set(expected_rules) or any(
        rule["blocking"] for rule in rules.values()
    ):
        raise ValueError(f"unexpected policy for {name}")
    findings = Counter(finding["rule_id"] for finding in report["findings"])
    (output / f"{name}.json").write_bytes(raw)
    return {
        **timings,
        "report_sha256": hashlib.sha256(raw).hexdigest(),
        "config_digest": report["config_digest"],
        "tool_version": report["tool_version"],
        "findings": {rule: findings[rule] for rule in rules},
    }


def check_command(binary, source, settings):
    return [
        binary,
        "check",
        "--root",
        source,
        "--format",
        "json",
        "--profile",
        "default",
        "--workers",
        str(settings["workers"]),
        "--max-file-bytes",
        str(settings["max_file_bytes"]),
    ]


def scan_holdout(binary, repo, spec, settings, name, run, output):
    with tempfile.TemporaryDirectory() as tmp:
        work = Path(tmp)
        source = work / "source"
        files = materialize(
            repo,
            spec["revision"],
            [spec["root"]],
            [spec["suffix"]],
            source,
            spec.get("exclude"),
        )
        policy = (
            "[frontend]\ninclude_paths = " + json.dumps(spec["include_paths"]) + "\n"
        )
        (source / ".slopjeger.toml").write_text(policy, encoding="utf-8")
        expected_bytes = sum(file["bytes"] for file in files)
        receipt = {**run, "corpus": spec, "files": files, "scans": {}}
        command = check_command(binary, source, settings)
        defaults = settings["default_rules"]
        project = sorted(defaults + settings["project_additions"])
        for kind, expected_rules, flags in (
            ("default", defaults, []),
            ("project", project, ["--only", ",".join(project)]),
        ):
            raw, timings = measure(command + flags, work / "rss", run["runs_per_scan"])
            report = json.loads(raw)
            coverage = report["coverage"]
            if (coverage["eligible_files"], coverage["eligible_bytes"]) != (
                len(files),
                expected_bytes,
            ):
                raise ValueError(f"unexpected input coverage for {name}/{kind}")
            receipt["scans"][kind] = save_scan(
                output, f"{name}-{kind}", raw, timings, report, expected_rules
            )
        (output / f"{name}-run.json").write_text(
            json.dumps(receipt, indent=2) + "\n", encoding="utf-8"
        )


def init_snapshot(source):
    git = ["git", "-C", source]
    env = {
        **env_without_git_overrides(),
        "GIT_CONFIG_GLOBAL": os.devnull,
        "GIT_CONFIG_NOSYSTEM": "1",
        "GIT_AUTHOR_NAME": "slopjeger",
        "GIT_AUTHOR_EMAIL": "pilot@example.invalid",
        "GIT_COMMITTER_NAME": "slopjeger",
        "GIT_COMMITTER_EMAIL": "pilot@example.invalid",
        "GIT_AUTHOR_DATE": "2000-01-01T00:00:00Z",
        "GIT_COMMITTER_DATE": "2000-01-01T00:00:00Z",
    }
    subprocess.run(
        git + ["init", "-q", "-b", "main", "--template=", "--object-format=sha1"],
        check=True,
        env=env,
    )
    return git, env


def commit_snapshot(git, env, message):
    subprocess.run(git + ["add", "--", "."], check=True, env=env)
    subprocess.run(git + ["commit", "-qm", message], check=True, env=env)
    return subprocess.check_output(
        git + ["rev-parse", "HEAD"], env=env, text=True
    ).strip()


def materialize_revision(repo, revision, spec, destination):
    entries = materialize(repo, revision, spec["roots"], spec["suffixes"], destination)
    context = []
    if header_roots := spec.get("header_roots"):
        entry_paths = {entry["path"] for entry in entries}
        headers = materialize(
            repo,
            revision,
            header_roots,
            [".h", ".hh", ".hpp", ".hxx", ".ipp", ".inl", ".tpp"],
            destination,
        )
        context = [header for header in headers if header["path"] not in entry_paths]
    return entries, context


def scan_revision_pair(
    binary, repo, spec, pair, policy, settings, run, output, external_paths=()
):
    roots, suffixes = spec["roots"], spec["suffixes"]
    rules = sorted(
        settings["default_rules"]
        + settings["project_additions"]
        + settings["review_additions"]
    )
    name = pair["name"]
    with tempfile.TemporaryDirectory() as tmp:
        work = Path(tmp)
        base_source = work / "base"
        source = work / "source"
        base, base_headers = materialize_revision(repo, pair["base"], spec, base_source)
        (base_source / ".slopjeger.toml").write_bytes(policy)
        git, env = init_snapshot(base_source)
        projected_base = commit_snapshot(git, env, pair["base"])

        current, current_headers = materialize_revision(
            repo, pair["revision"], spec, source
        )
        (source / ".slopjeger.toml").write_bytes(policy)
        (base_source / ".git").rename(source / ".git")
        # Track additions even if the user's Git ignore rules would hide them.
        subprocess.run(["git", "-C", source, "add", "--all"], check=True, env=env)
        command = check_command(binary, source, settings) + [
            "--diff",
            projected_base,
            "--only",
            ",".join(rules),
        ]
        for path in external_paths:
            command.extend(("--external-include-path", path))
        raw, timings = measure(command, work / "rss", run["runs_per_scan"])
        report = json.loads(raw)
        comparison = report["comparison"]
        if comparison["base_revision"] != projected_base or comparison.get(
            "changed_policy"
        ):
            raise ValueError(f"unexpected revision or policy change for {name}")
        for side, files, coverage in (
            ("base", base, comparison["base_coverage"]),
            ("current", current, report["coverage"]),
        ):
            if (coverage["eligible_files"], coverage["eligible_bytes"]) != (
                len(files),
                sum(file["bytes"] for file in files),
            ):
                raise ValueError(f"unexpected input coverage for {name}/{side}")
        receipt = {
            **run,
            "repository": spec["repository"],
            "license": spec["license"],
            "roots": roots,
            "suffixes": suffixes,
            "revisions": pair,
            "projected_base": projected_base,
            "policy_sha256": hashlib.sha256(policy).hexdigest(),
            "external_include_paths": [str(path) for path in external_paths],
            "files": {"base": base, "current": current},
            "comparison_counts": comparison["counts"],
            "scan": save_scan(output, name, raw, timings, report, rules),
        }
        if base_headers or current_headers:
            receipt["context_headers"] = {
                "base": base_headers,
                "current": current_headers,
            }
        (output / f"{name}-run.json").write_text(
            json.dumps(receipt, indent=2) + "\n", encoding="utf-8"
        )


def scan_small_files(binary, settings, run, output):
    """Measure a plain check and a two-snapshot check of the same current inputs."""
    file_count = 125
    functions_per_file = 10
    with tempfile.TemporaryDirectory() as tmp:
        work = Path(tmp)
        source = work / "source"
        source.mkdir()
        function = (
            "int choose_{index}(bool enabled) {{\n"
            "    if (enabled) {{\n"
            "        return 1;\n"
            "    }} else {{\n"
            "        return 0;\n"
            "    }}\n"
            "}}\n\n"
        )
        for file in range(file_count):
            data = "".join(
                function.format(index=functions_per_file * file + index)
                for index in range(functions_per_file)
            )
            (source / f"choice_{file}.cpp").write_bytes(data.encode("ascii"))

        git, env = init_snapshot(source)
        commit_snapshot(git, env, "Clean choices")
        edited = source / "choice_0.cpp"
        current = edited.read_bytes().replace(b"return 0;", b"return 1;", 1)
        edited.write_bytes(current)

        command = check_command(binary, source, settings)
        receipt = {
            **run,
            "files": file_count,
            "lines": file_count * functions_per_file * function.count("\n"),
            "scans": {},
        }
        plain_findings = None
        for kind, flags in (("default", []), ("diff", ["--diff", "HEAD"])):
            raw, timings = measure(command + flags, work / "rss", run["runs_per_scan"])
            report = json.loads(raw)
            coverage = report["coverage"]
            if (
                not coverage["complete"]
                or coverage["analyzed_files"] != receipt["files"]
            ):
                raise ValueError(f"incomplete current coverage for small-files/{kind}")
            sites = [
                (finding["rule_id"], finding["path"]) for finding in report["findings"]
            ]
            if sites != [("bug.branch-clone", edited.name)]:
                raise ValueError(f"unexpected current findings for small-files/{kind}")
            match = report["findings"][0]["range"]
            branch = current[match["start_byte"] : match["end_byte"]]
            if (
                branch
                != b"if (enabled) {\n        return 1;\n    } else {\n        return 1;\n    }"
            ):
                raise ValueError(f"unexpected branch span for small-files/{kind}")
            if kind == "default":
                plain_findings = report["findings"]
            else:
                if report["findings"] != plain_findings:
                    raise ValueError("comparison findings differ from the plain scan")
                comparison = report["comparison"]
                base = comparison["base_coverage"]
                if not base["complete"] or base["analyzed_files"] != receipt["files"]:
                    raise ValueError("incomplete base coverage for small-files/diff")
                if {
                    key: count for key, count in comparison["counts"].items() if count
                } != {"introduced": 1}:
                    raise ValueError(
                        "unexpected comparison counts for small-files/diff"
                    )
            receipt["scans"][kind] = save_scan(
                output,
                f"small-files-{kind}",
                raw,
                timings,
                report,
                settings["default_rules"],
            )
        (output / "small-files-run.json").write_text(
            json.dumps(receipt, indent=2) + "\n", encoding="utf-8"
        )


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument(
        "fmt",
        type=Path,
        nargs="?",
        help="local Git repository containing the pinned fmt revision",
    )
    parser.add_argument(
        "spdlog",
        type=Path,
        nargs="?",
        help="local Git repository containing the pinned spdlog revision",
    )
    manifest = Path(__file__).with_name("corpora.toml")
    settings = tomllib.loads(manifest.read_text(encoding="utf-8"))
    for name in settings["revision_scan"]:
        parser.add_argument(
            f"--{name.replace('_', '-')}",
            type=Path,
            help=f"local Git repository containing the pinned {name} revisions",
        )
    parser.add_argument("--binary", type=Path, default=Path("target/release/slopjeger"))
    parser.add_argument("--output", type=Path, default=Path("target/pilot"))
    parser.add_argument(
        "--external-include-path",
        type=Path,
        action="append",
        default=[],
        help="append a host include directory for the revision scans",
    )
    parser.add_argument(
        "--runs",
        type=int,
        default=20,
        help="measured processes per scan after one warm-up",
    )
    args = parser.parse_args()
    if args.runs < 1:
        parser.error("--runs must be positive")
    revisions = [
        (getattr(args, name), spec)
        for name, spec in settings["revision_scan"].items()
        if getattr(args, name) is not None
    ]
    if bool(args.fmt) != bool(args.spdlog):
        parser.error("supply the fmt and spdlog repositories together")
    if not (args.fmt or revisions):
        parser.error("supply a revision repository or both fmt and spdlog repositories")
    binary = args.binary.resolve()
    with binary.open("rb") as executable:
        binary_sha256 = hashlib.file_digest(executable, "sha256").hexdigest()
    run = {
        "binary_sha256": binary_sha256,
        "workers": settings["pilot"]["workers"],
        "runs_per_scan": args.runs,
    }
    args.output.mkdir(parents=True, exist_ok=True)
    if args.fmt:
        for name in ("fmt", "spdlog"):
            scan_holdout(
                binary,
                getattr(args, name),
                settings["holdout"][name],
                settings["pilot"],
                name,
                run,
                args.output,
            )
        scan_small_files(binary, settings["pilot"], run, args.output)
    for repo, spec in revisions:
        policy = (manifest.parent / spec["policy"]).read_bytes()
        for pair in spec["pairs"]:
            scan_revision_pair(
                binary,
                repo,
                spec,
                pair,
                policy,
                settings["pilot"],
                run,
                args.output,
                [path.absolute() for path in args.external_include_path],
            )


if __name__ == "__main__":
    main()
