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
