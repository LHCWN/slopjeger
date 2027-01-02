"""Build a pilot archive and replay the offline acceptance fixtures."""

import argparse
import hashlib
import json
import os
from pathlib import Path
import re
import shutil
import subprocess
import tempfile


ROOT = Path(__file__).resolve().parents[1]
FIXTURES = ROOT / "crates/slopjeger-cli/tests/fixtures"
MUSL = "x86_64-unknown-linux-musl"
WINDOWS = "x86_64-pc-windows-msvc"
HOST_TARGETS = {
    "x86_64-unknown-linux-gnu": MUSL,
    MUSL: MUSL,
    WINDOWS: WINDOWS,
}
ARCHIVE_FILES = (
    "README.md",
    "CHANGELOG.md",
    "FAQ.md",
    "Cargo.lock",
    "CONTRIBUTING.md",
    "examples/slopjeger.toml",
    "crates/slopjeger-core/THIRD_PARTY.md",
    "crates/slopjeger-core/LICENSE-Pathologist",
)
NOTICE_NAME = re.compile(r"^(?:LICEN[CS]E|NOTICE|COPYRIGHT|COPYING)(?:[-_.]|$)", re.I)
UPSTREAM_NOTICES = {"tree-sitter-0.25.10", "tree-sitter-cpp-0.23.4"}


def capture(*args, cwd=ROOT, env=None, exit_code=0):
    result = subprocess.run(args, cwd=cwd, env=env, capture_output=True)
    if result.returncode != exit_code or result.stderr:
        details = (result.stderr or result.stdout).decode("utf-8", errors="replace")
        raise RuntimeError(f"{args!r} returned {result.returncode}\n{details}")
    return result.stdout


def require(condition, message):
    if not condition:
        raise RuntimeError(message)


def smoke(binary, scratch, version, git_env):
    offline = dict(git_env, PATH="")

    def run(root, *args, exit_code=0):
        return capture(binary, *args, cwd=root, env=offline, exit_code=exit_code)

    def golden(actual, name):
        expected = (FIXTURES / "golden" / f"{name}.json").read_bytes()
        require(actual == expected, f"Packaged CLI did not match the {name} golden")

    require(
        run(scratch, "--version").strip() == f"slopjeger {version}".encode(),
        "Packaged CLI version differs from Cargo metadata",
    )

    branch = scratch / "syntax"
    branch.mkdir()
    source = (FIXTURES / "branch-clone/main.cpp").read_bytes()
    clean = source.replace(b"return 1;", b"return 2;", 1)
    main = branch / "main.cpp"
    main.write_bytes(source)
    branch_check = ("check", ".", "--only=bug.branch-clone", "--format=json")
    advisory = run(branch, *branch_check)
    golden(advisory, "advisory")
    main.write_bytes(clean)
    golden(run(branch, *branch_check), "clean")
    golden(
        run(branch, "check", ".", "--only=bug.typo", "--format=json", exit_code=2),
        "failure",
    )

    semantic = scratch / "semantic"
    shutil.copytree(FIXTURES / "lossy-conversion", semantic)
    semantic_check = (
        "check",
        "main.cpp",
        "--only=errors.lossy-conversion",
        "--format=json",
    )
    golden(run(semantic, *semantic_check), "lossy-conversion")
    header = semantic / "include/api.hpp"
    declaration = b"std::expected<Value, Error> open(Path const&, int = 0);"
    header.write_bytes(header.read_bytes().replace(declaration, b""))
    golden(run(semantic, *semantic_check), "lossy-conversion-unresolved")

    def git(*args):
        return capture(
            "git", "-c", "core.autocrlf=false", *args, cwd=branch, env=git_env
        )

    git("init", "--quiet", "--template=")
    git("add", "main.cpp")
    git(
        "-c",
        "user.name=Fixture",
        "-c",
        "user.email=fixture@example.test",
        "commit",
        "--quiet",
        "-m",
        "Base",
    )
    main.write_bytes(source)
    report = json.loads(run(branch, *branch_check, "--diff=HEAD"))
    comparison = report["comparison"]
    counts = dict.fromkeys(
        (
            "introduced",
            "unchanged",
            "resolved",
            "uncertain",
            "suppressed",
            "baselined",
            "stale",
        ),
        0,
    )
    counts["introduced"] = 1
    require(
        comparison["counts"] == counts
        and comparison["base_coverage"]["complete"]
        and report["coverage"]["complete"]
        and report["findings"] == json.loads(advisory)["findings"],
        "Expected one introduced branch clone with the original ranges and complete coverage",
    )

    # Exercise the shipped example without replacing the fixture's own policy.
    shutil.copyfile(
        binary.parent / "examples/slopjeger.toml", branch / ".slopjeger.toml"
    )
    result = json.loads(run(branch, "check", ".", "--format=json"))
    require(
        "errors.lossy-conversion" in result["active_config"]["rules"],
        "The example configuration did not enable errors.lossy-conversion",
    )


def sha256(path):
    with path.open("rb") as stream:
        return hashlib.file_digest(stream, "sha256").hexdigest()


def copy_source_files(root, staged, git_env, extra_files):
    paths = capture(
        "git", "ls-files", "-z", "--", "docs/", *extra_files, cwd=root, env=git_env
    )
    tracked = {Path(path) for path in paths.decode("utf-8").split("\0") if path}
    missing = set(map(Path, extra_files)) - tracked
    require(not missing, f"Archive files must be tracked by Git: {sorted(missing)}")
    for path in sorted(tracked):
        source = root / path
        require(
            source.is_file() and source.resolve() == source,
            f"Archive input must be a regular file without symlinks: {path}",
        )
        destination = staged / path
        destination.parent.mkdir(parents=True, exist_ok=True)
        shutil.copyfile(source, destination)


def collect_notices(notices, packages, target):
    for package in sorted(packages, key=lambda item: (item["name"], item["version"])):
        label = f"{package['name']}-{package['version']}"
        root = Path(package["manifest_path"]).parent
        files = {
            path.relative_to(root): path
            for path in root.rglob("*")
            if NOTICE_NAME.match(path.name) and path.is_file()
        }
        if package["license_file"]:
            path = Path(package["license_file"])
            files[Path(path.name)] = root / path
        if label in UPSTREAM_NOTICES:
            files[Path("LICENSE-upstream")] = ROOT / f"tools/pilot-notices/{label}.txt"
        if package["name"] == "tree-sitter":
            icu = Path("src/unicode/LICENSE")
            require(
                icu in files, "The Tree-sitter ICU notice is missing from the crate"
            )
        require(
            any(len(path.parts) == 1 for path in files),
            f"No package notice found for compiled dependency {label}",
        )
        for path, source in sorted(files.items()):
            destination = notices / label / path
            destination.parent.mkdir(parents=True, exist_ok=True)
            shutil.copyfile(source, destination)

    sysroot = Path(capture("rustc", "--print", "sysroot").decode().strip())
    rust_doc = sysroot / "share/doc/rust"
    rust_notices = notices / "rust"
    rust_notices.mkdir()
    for name in ("COPYRIGHT.html", "COPYRIGHT-library.html"):
        shutil.copyfile(rust_doc / name, rust_notices / name)
    shutil.copytree(rust_doc / "licenses", rust_notices / "licenses")
    if target == MUSL:
        shutil.copyfile(
            ROOT / "tools/pilot-notices/musl-1.2.5.txt", notices / "musl-1.2.5.txt"
        )


def build(target):
    args = [
        "cargo",
        "rustc",
        "--release",
        "--locked",
        "--offline",
        "--target",
        target,
        "-p",
        "slopjeger-cli",
        "--bin",
        "slopjeger",
        "--message-format=json-render-diagnostics",
    ]
    env = os.environ.copy()
    if target == MUSL:
        env.setdefault("CC_x86_64_unknown_linux_musl", "musl-gcc")
        # Use the startup objects and libc from the pinned Rust musl target.
        args.extend(
            ("--", "-C", "link-self-contained=yes", "-C", "target-feature=+crt-static")
        )
    result = subprocess.run(args, stdout=subprocess.PIPE, cwd=ROOT, env=env, check=True)
    artifacts = [
        message
        for line in result.stdout.splitlines()
        if (message := json.loads(line))["reason"] == "compiler-artifact"
    ]
    binary = next(
        Path(artifact["executable"])
        for artifact in artifacts
        if artifact.get("executable") and artifact["target"]["kind"] == ["bin"]
    )
    return binary, {artifact["package_id"] for artifact in artifacts}


def package(output):
    rustc = capture("rustc", "-vV").decode()
    host = next(
        line.removeprefix("host: ")
        for line in rustc.splitlines()
        if line.startswith("host: ")
    )
    require(host in HOST_TARGETS, f"No pilot archive build configured for {host}")
    target = HOST_TARGETS[host]
    archive_format, extension = (
        ("gztar", ".tar.gz") if target == MUSL else ("zip", ".zip")
    )
    metadata = json.loads(
        capture(
            "cargo",
            "metadata",
            "--locked",
            "--offline",
            "--format-version=1",
        )
    )
    version = next(
        item["version"]
        for item in metadata["packages"]
        if item["name"] == "slopjeger-cli"
    )
    package_name = f"slopjeger-{version}-{target}"
    archive_name = package_name + extension
    checksum_name = archive_name + ".sha256"
    require(
        not (output / archive_name).exists() and not (output / checksum_name).exists(),
        f"Choose a fresh output directory. {archive_name} or its checksum already exists",
    )

    binary, built = build(target)
    packages = [
        item for item in metadata["packages"] if item["id"] in built and item["source"]
    ]
    # Ignore caller Git settings for provenance and fixture setup.
    git_env = {
        key: value
        for key, value in os.environ.items()
        if not key.upper().startswith("GIT_")
    }

    with tempfile.TemporaryDirectory(prefix="slopjeger-pilot-") as tmp:
        scratch = Path(tmp).resolve()
        staged = scratch / package_name
        staged.mkdir()
        shutil.copy2(binary, staged / binary.name)
        copy_source_files(ROOT, staged, git_env, ARCHIVE_FILES)
        collect_notices(staged / "notices", packages, target)

        audit = staged / "build-info"
        audit.mkdir()
        (audit / "rustc.txt").write_text(rustc, encoding="utf-8")
        revision = capture("git", "rev-parse", "HEAD", env=git_env)
        dirty = capture("git", "status", "--porcelain", env=git_env)
        (audit / "revision.txt").write_bytes(
            revision + b"working tree modified: " + (b"yes\n" if dirty else b"no\n")
        )
        for filename, target_filter, edges in (
            ("dependencies.txt", "all", "normal,build,dev"),
            ("features.txt", target, "features"),
        ):
            tree = capture(
                "cargo",
                "tree",
                "--offline",
                "--locked",
                "--target",
                target_filter,
                "-e",
                edges,
            )
            (audit / filename).write_bytes(tree)

        archive = Path(
            shutil.make_archive(
                str(scratch / staged.name),
                archive_format,
                root_dir=scratch,
                base_dir=staged.name,
            )
        )
        checksum = scratch / checksum_name
        checksum.write_text(
            f"{sha256(archive)}  {archive.name}\n", encoding="ascii", newline="\n"
        )

        installed = scratch / "installed"
        require(
            sha256(archive) == checksum.read_text().split()[0],
            "Archive checksum differs",
        )
        unpack_options = {"filter": "data"} if archive_format == "gztar" else {}
        shutil.unpack_archive(archive, installed, **unpack_options)
        extracted = installed / staged.name
        for path in (staged / "notices").rglob("*"):
            if path.is_file():
                copy = extracted / path.relative_to(staged)
                require(
                    path.read_bytes() == copy.read_bytes(),
                    f"Archive notice differs: {copy.name}",
                )
        if target == MUSL:
            elf = capture(
                "readelf",
                "--wide",
                "--program-headers",
                "--dynamic",
                extracted / binary.name,
                env=dict(os.environ, LC_ALL="C"),
            )
            require(
                b"INTERP" not in elf and b"(NEEDED)" not in elf,
                "The musl executable requires a dynamic loader or shared libraries",
            )
        git_env.update(
            GIT_CONFIG_NOSYSTEM="1", GIT_CONFIG_GLOBAL=str(scratch / "empty-gitconfig")
        )
        smoke(extracted / binary.name, scratch, version, git_env)

        output.mkdir(parents=True, exist_ok=True)
        shutil.move(archive, output / archive_name)
        shutil.move(checksum, output / checksum_name)

    print(f"Offline archive smoke passed for {version} on {target}")
    print(output / archive_name)
    print(output / checksum_name)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--output", type=Path, default=ROOT / "target/pilot-package")
    args = parser.parse_args()
    try:
        package(args.output.resolve())
    except (OSError, RuntimeError, subprocess.CalledProcessError) as error:
        parser.exit(1, f"{error}\n")


if __name__ == "__main__":
    main()
