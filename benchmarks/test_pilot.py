"""Run after building the release CLI with `python3 -B -m unittest discover -s benchmarks`."""

import json
import os
from pathlib import Path
import subprocess
import tempfile
import tomllib
import unittest
from unittest.mock import patch

import pilot


class PilotTest(unittest.TestCase):
    def test_revision_scan_uses_pinned_blobs_and_keeps_partial_coverage(self):
        benchmarks = Path(__file__).resolve().parent
        binary = benchmarks.parent / "target/release/slopjeger"
        manifest = tomllib.loads((benchmarks / "corpora.toml").read_text())
        spec = manifest["revision_scan"]["llvm"]
        policy = (benchmarks / spec["policy"]).read_bytes()
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            repo = root / "repo"
            component = Path("llvm/lib/Transforms/Vectorize/SandboxVectorizer")
            source = repo / component
            source.mkdir(parents=True)
            git, env = pilot.init_snapshot(repo)
            branch = b"if (enabled) { return 1; } else { return 0; }"
            original = b"int choose(bool enabled) { " + branch + b" }\n"
            (source / "choice.cpp").write_bytes(original)
            (source / "valid.cpp").write_bytes(original.replace(b"choose", b"valid"))
            (source / "unsupported.cpp").write_bytes(b'#include "absent.h"\n')
            (source / "obsolete.cpp").write_bytes(b"int obsolete() { return 2; }\n")
            base = pilot.commit_snapshot(git, env, "Base")

            changed = original.replace(b"return 0;", b"return 1;")
            (source / "choice.cpp").write_bytes(changed)
            (source / "obsolete.cpp").unlink()
            (source / "replacement.cpp").write_bytes(
                b"int replacement() { return 3; }\n"
            )
            current = pilot.commit_snapshot(git, env, "Current")
            (source / "choice.cpp").write_bytes(original)
            original_index = (repo / ".git/index").read_bytes()
            output = root / "output"
            output.mkdir()

            pair = {"name": "review", "base": base, "revision": current}
            pilot.scan_revision_pair(
                binary,
                repo,
                spec,
                pair,
                policy,
                manifest["pilot"],
                {"runs_per_scan": 1},
                output,
            )

            self.assertEqual((repo / ".git/index").read_bytes(), original_index)
            self.assertEqual((source / "choice.cpp").read_bytes(), original)
            report = json.loads((output / "review.json").read_bytes())
            receipt = json.loads((output / "review-run.json").read_bytes())
            self.assertEqual(receipt["revisions"], pair)
            comparison = report["comparison"]
            self.assertEqual(comparison["base_revision"], receipt["projected_base"])
            self.assertEqual(comparison["counts"]["introduced"], 1)
            self.assertEqual(comparison.get("changed_policy", []), [])
            self.assertEqual(
                report["active_config"]["frontend"]["defines"], ["NDEBUG=1"]
            )
            for side, expected in (
                ("base", "obsolete.cpp"),
                ("current", "replacement.cpp"),
            ):
                names = {Path(file["path"]).name for file in receipt["files"][side]}
                self.assertEqual(
                    names, {"choice.cpp", "valid.cpp", "unsupported.cpp", expected}
                )
            for coverage in (report["coverage"], comparison["base_coverage"]):
                self.assertEqual(coverage["analyzed_files"], 3)
                self.assertEqual(coverage["partial_files"], 1)
                self.assertEqual(coverage["stages"]["project_index"], 4)
                self.assertEqual(coverage["stages"]["recovered_index"], 1)
                self.assertIn(
                    ((component / "unsupported.cpp").as_posix(), "missing_include"),
                    {(issue["path"], issue["reason"]) for issue in coverage["issues"]},
                )
            (finding,) = report["findings"]
            self.assertEqual(finding["rule_id"], "bug.branch-clone")
            self.assertEqual(finding["path"], (component / "choice.cpp").as_posix())
            span = finding["range"]
            self.assertEqual(
                changed[span["start_byte"] : span["end_byte"]],
                branch.replace(b"return 0;", b"return 1;"),
            )

    def test_comparison_preserves_caller_repository_and_index(self):
        benchmarks = Path(__file__).resolve().parent
        binary = benchmarks.parent / "target/release/slopjeger"
        settings = tomllib.loads((benchmarks / "corpora.toml").read_text())["pilot"]
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            caller = root / "caller"
            caller.mkdir()
            git = ["git", "-C", caller]
            env = {
                "PATH": os.environ["PATH"],
                "GIT_CONFIG_GLOBAL": os.devnull,
                "GIT_CONFIG_NOSYSTEM": "1",
            }
            subprocess.run(
                git + ["init", "-q", "-b", "caller", "--template="], check=True, env=env
            )
            index = root / "alternate.index"
            env["GIT_INDEX_FILE"] = str(index)
            (caller / "sentinel").write_bytes(b"staged by the caller\n")
            subprocess.run(git + ["add", "--", "sentinel"], check=True, env=env)
            original_index = index.read_bytes()
            original_head = (caller / ".git/HEAD").read_bytes()
            output = root / "output"
            output.mkdir()

            with patch.dict(
                os.environ,
                GIT_INDEX_FILE=str(index),
                GIT_DIR=str(caller / ".git"),
                GIT_WORK_TREE=str(caller),
            ):
                pilot.scan_small_files(binary, settings, {"runs_per_scan": 1}, output)

            self.assertEqual(index.read_bytes(), original_index)
            self.assertEqual((caller / ".git/HEAD").read_bytes(), original_head)
            report = json.loads((output / "small-files-diff.json").read_bytes())
            self.assertEqual(report["comparison"]["counts"]["introduced"], 1)
