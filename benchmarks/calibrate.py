"""Linux M0 calibration. Run from the repository root with Python 3.11+."""
import argparse
import hashlib
import math
import os
from pathlib import Path
import statistics
import subprocess
import tempfile
import time
import tomllib

BIN = Path("target/release/examples").resolve()
RUNS = 25


def materialize(repo, dest):
    spec = tomllib.loads(Path("benchmarks/corpora.toml").read_text())["development"]
    git = ["git", "-C", repo]
    rev = spec["revision"]
    names = subprocess.check_output(
        git + ["ls-tree", "-rz", "--name-only", rev, "--", spec["root"]]
    ).split(b"\0")[:-1]
    names = [name for name in names if name.endswith(spec["suffix"].encode())]
    if len(names) != spec["files"]:
        raise ValueError(f"unexpected corpus size: {len(names)}")
    paths = []
    for name in names:
        # Never check out or execute files from the corpus.
        data = subprocess.check_output(git + ["cat-file", "blob", f"{rev}:{name.decode()}"])
        if len(data) > spec["max_file_bytes"]:
            raise ValueError(f"oversized input: {name!r}")
        path = dest / f"{len(paths)}.cpp"
        path.write_bytes(data)
        paths.append(path)
    return paths


def measure(program, args, work):
    rss = work / "rss"
    command = ["/usr/bin/time", "-f", "%M", "-o", rss, BIN / program, *args]
    samples = []
    peak = 0
    expected = subprocess.check_output(command, cwd=work)  # warm-up
    for _ in range(RUNS):
        start = time.perf_counter_ns()
        output = subprocess.check_output(command, cwd=work)
        samples.append((time.perf_counter_ns() - start) / 1e6)
        if output != expected:
            raise ValueError(f"unstable output: {program}")
        # GNU time reports maximum resident set size in KiB on Linux.
        peak = max(peak, int(rss.read_text()))
    p95 = sorted(samples)[math.ceil(RUNS * .95) - 1]
    print(f"{program}: median={statistics.median(samples):.3f}ms p95={p95:.3f}ms "
          f"peak={peak}KiB sha256={hashlib.sha256(expected).hexdigest()}", flush=True)
    if args:
        print(expected.decode().strip())


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("llvm", type=Path, help="local llvm-project Git repository")
    options = parser.parse_args()
    subprocess.run(["cargo", "build", "--locked", "--release", "--examples"],
                   check=True, env={**os.environ, "CARGO_TARGET_DIR": str(BIN.parent.parent)})
    with tempfile.TemporaryDirectory() as tmp:
        work = Path(tmp)
        files = materialize(options.llvm, work)
        measure("parser_probe", [], work)
        measure("semantic_probe", [], work)
        measure("raw_corpus", files, work)
