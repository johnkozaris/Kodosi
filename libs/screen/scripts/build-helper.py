#!/usr/bin/env python3
"""Builds the Kodosi Screen helper executable into <output-dir> and prints its path.
On macOS the app places it in Contents/Helpers/kodosi-screen; on Linux and Windows the app
places it next to the kodosi program. With --notices <dir>, also writes the licenses of its
Rust crates to <dir>."""

from __future__ import annotations

import argparse
import subprocess
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parents[3]
WORKSPACE = ROOT / "libs/screen"
sys.path.insert(0, str(ROOT / "scripts/dev"))
from rust_programs import cargo_environment, host_target, place, write_licenses

EXECUTABLE = "kodosi-screen"


def main() -> None:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--output-dir", type=Path, required=True)
    parser.add_argument("--target", default="aarch64-apple-darwin")
    parser.add_argument("--notices", type=Path)
    parser.add_argument("--debug", action="store_true", help="a quick build for development")
    arguments = parser.parse_args()
    profile = "debug" if arguments.debug else "release"
    use_host_dir = arguments.debug and arguments.target == host_target()
    target_dir = WORKSPACE / "target"
    command = [
        "cargo", "build", "--locked", "--quiet",
        "--manifest-path", str(WORKSPACE / "Cargo.toml"),
        "--target-dir", str(target_dir),
        "--package", "screen-helper",
    ]
    if not use_host_dir:
        command += ["--target", arguments.target]
    if not arguments.debug:
        command.append("--release")
    subprocess.run(command, cwd=ROOT, check=True, env=cargo_environment(arguments.target))
    name = EXECUTABLE + (".exe" if arguments.target.endswith("-windows-msvc") else "")
    built = (target_dir / profile / name) if use_host_dir else (target_dir / arguments.target / profile / name)
    if not arguments.debug and arguments.target == "x86_64-unknown-linux-gnu":
        # NASM records absolute source paths outside Cargo's trim-paths. Keep function names.
        stripped = built.with_suffix(".stripped")
        subprocess.run(["strip", "--strip-debug", "-o", stripped, built], check=True)
        built = stripped
    program = arguments.output_dir.resolve() / name
    place(built, program)
    if arguments.notices:
        write_licenses(WORKSPACE / "Cargo.toml", "screen-helper", arguments.target, arguments.notices)
    print(program)


if __name__ == "__main__":
    main()
