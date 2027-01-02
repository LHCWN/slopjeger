import os
from pathlib import Path
import runpy
import subprocess
import tempfile
import unittest


copy_source_files = runpy.run_path(str(Path(__file__).with_name("package-pilot.py")))[
    "copy_source_files"
]


class ArchiveSources(unittest.TestCase):
    def test_only_tracked_documentation_is_staged(self):
        with tempfile.TemporaryDirectory() as tmp:
            workspace = Path(tmp).resolve()
            root = workspace / "checkout"
            docs = root / "docs"
            docs.mkdir(parents=True)
            env = {
                key: value
                for key, value in os.environ.items()
                if not key.upper().startswith("GIT_")
            }
            env.update(
                GIT_CONFIG_NOSYSTEM="1", GIT_CONFIG_GLOBAL=str(workspace / "no-config")
            )

            def git(*args):
                return subprocess.check_output(["git", *args], cwd=root, env=env)

            git("init", "--quiet")
            (root / ".git/info/exclude").write_bytes(b"/docs/ignored.md\n")
            (docs / "reference.md").write_bytes(b"Approved documentation\n")
            (docs / "untracked.md").write_bytes(b"Local draft\n")
            (docs / "ignored.md").write_bytes(b"Private notes\n")
            (root / "README.md").write_bytes(b"Project readme\n")
            git("-c", "core.autocrlf=false", "add", "README.md", "docs/reference.md")
            git("check-ignore", "docs/ignored.md")

            staged = workspace / "archive"
            copy_source_files(root, staged, env, ("README.md",))
            self.assertEqual((staged / "README.md").read_bytes(), b"Project readme\n")
            self.assertEqual(
                [path.name for path in (staged / "docs").iterdir()], ["reference.md"]
            )


if __name__ == "__main__":
    unittest.main()
