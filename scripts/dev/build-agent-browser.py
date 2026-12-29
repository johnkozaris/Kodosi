#!/usr/bin/env python3
"""Build the pinned agent-browser CLI with Kodosi's dependency lockfile."""

from __future__ import annotations

import argparse
import hashlib
import os
import shutil
import subprocess
import sys
import tempfile
from collections.abc import Iterator
from contextlib import contextmanager
from pathlib import Path

from rust_programs import place, program, write_licenses
from worktree import file_lock, git, pins, shared_root

ROOT = Path(__file__).resolve().parents[2]
PIN = ROOT / "third_party/AgentBrowser.lock"
LOCK = ROOT / "third_party/agent-browser/Cargo.lock"
PATCH = LOCK.with_name("dependencies.patch")
REPOSITORY = "https://github.com/vercel-labs/agent-browser.git"
WORK = shared_root(ROOT) / ".tools/agent-browser"
CALLER_SETTINGS = ("CFLAGS", "CPPFLAGS", "CXXFLAGS", "RUSTFLAGS", "CARGO_ENCODED_RUSTFLAGS")


def source(commit: str) -> Path:
    folder = WORK / commit
    if not (folder / "cli/Cargo.toml").is_file():
        WORK.mkdir(parents=True, exist_ok=True)
        fetched = Path(tempfile.mkdtemp(prefix=".fetch-", dir=WORK))
        try:
            git(fetched, "init", "--quiet")
            git(fetched, "fetch", "--quiet", "--depth", "1", REPOSITORY, commit)
            git(fetched, "-c", "advice.detachedHead=false", "checkout", "--quiet", "FETCH_HEAD")
            os.replace(fetched, folder)
        finally:
            shutil.rmtree(fetched, ignore_errors=True)
    if git(folder, "rev-parse", "HEAD") != commit or git(folder, "status", "--porcelain", "--untracked-files=no"):
        raise SystemExit(f"{folder} is not commit {commit}. Delete it and build again.")
    return folder


@contextmanager
def prepared(folder: Path) -> Iterator[Path]:
    # Keep the commit hash out of the Windows linker's paths. The lock protects this copy.
    tree = WORK / ".build"
    if tree.exists():
        shutil.rmtree(tree)
    tree.mkdir()
    try:
        checkout = (f"--git-dir={folder / '.git'}", "--work-tree=.")
        git(tree, *checkout, "-c", "core.autocrlf=false", "checkout-index", "--all")
        git(tree, *checkout, "apply", str(PATCH))
        yield tree
    finally:
        shutil.rmtree(tree, ignore_errors=True)


def cached_program(folder: Path, target: str) -> Path:
    rust = subprocess.run(["rustc", "--version", "--verbose"], cwd=ROOT, check=True, stdout=subprocess.PIPE, text=True).stdout
    config = (ROOT / ".cargo/config.toml").read_text("utf-8")
    made_with = "\n".join([rust, config, *(os.environ.get(name, "") for name in CALLER_SETTINGS)])
    key = hashlib.sha256(made_with.encode() + LOCK.read_bytes() + PATCH.read_bytes()).hexdigest()[:16]
    return folder / "bin" / target / key / program("agent-browser", target)


def build(folder: Path, tree: Path, target: str, built: Path) -> None:
    environment = {
        **os.environ,
        "CARGO_INCREMENTAL": "0",
        "SOURCE_DATE_EPOCH": git(folder, "log", "-1", "--format=%ct"),
    }
    cargo_target = tree / "target"
    subprocess.run(
        ["cargo", "build", "--release", "--locked", "--quiet",
         "--manifest-path", str(tree / "cli/Cargo.toml"),
         "--target", target, "--target-dir", str(cargo_target)],
        cwd=ROOT, env=environment, check=True, stdout=sys.stderr)
    place(cargo_target / target / "release" / built.name, built)


def notices(folder: Path, target: str, output: Path) -> None:
    shutil.rmtree(output, ignore_errors=True)
    output.mkdir(parents=True)
    shutil.copyfile(folder / "LICENSE", output / "LICENSE")
    for path in (PIN, PATCH):
        shutil.copyfile(path, output / path.name)
    write_licenses(folder / "cli/Cargo.toml", "agent-browser", target, output / "rust")


def main() -> None:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--target", help="Rust target, such as aarch64-apple-darwin")
    parser.add_argument("--output-dir", type=Path)
    parser.add_argument("--notices", type=Path)
    parser.add_argument("--cargo", nargs=argparse.REMAINDER, help="run a Cargo command on the patched source, such as update")
    arguments = parser.parse_args()
    if not arguments.cargo and not (arguments.target and arguments.output_dir):
        parser.error("--target and --output-dir are required for a build")
    # Cargo must use the same lockfile for updates, builds, notices and checks.
    os.environ["CARGO_RESOLVER_LOCKFILE_PATH"] = str(LOCK)
    with file_lock(WORK / ".lock"):
        folder = source(pins(PIN)["commit"])
        if arguments.cargo:
            command, *rest = arguments.cargo
            with prepared(folder) as tree:
                manifest = str(tree / "cli/Cargo.toml")
                raise SystemExit(subprocess.run(["cargo", command, "--manifest-path", manifest, *rest], cwd=ROOT).returncode)
        built = cached_program(folder, arguments.target)
        if not built.is_file() or arguments.notices:
            with prepared(folder) as tree:
                if not built.is_file():
                    build(folder, tree, arguments.target, built)
                if arguments.notices:
                    notices(tree, arguments.target, arguments.notices)
    if str(Path.home()).encode() in built.read_bytes():
        raise SystemExit(f"{built} names the home folder of the build")
    destination = arguments.output_dir / built.name
    place(built, destination)
    print(destination)


if __name__ == "__main__":
    main()
