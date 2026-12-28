"""What the scripts that build Kodosi's Rust programs share."""

from __future__ import annotations

import filecmp
import os
import subprocess
import sys
from pathlib import Path

from worktree import clone_or_copy

ROOT = Path(__file__).resolve().parents[2]
XCODE_SETTINGS = (
    "SDKROOT", "DEVELOPER_DIR", "TOOLCHAINS", "CC", "CXX", "LD", "AR", "CFLAGS", "CXXFLAGS",
    "LDFLAGS", "CPATH", "IPHONEOS_DEPLOYMENT_TARGET",
)


def host_target() -> str:
    about = subprocess.run(["rustc", "-vV"], cwd=ROOT, check=True, stdout=subprocess.PIPE, text=True).stdout
    return next(line.removeprefix("host: ") for line in about.splitlines() if line.startswith("host: "))


def program(name: str, target: str) -> str:
    return f"{name}.exe" if target.endswith("-windows-msvc") else name


def cargo_environment(target: str) -> dict[str, str]:
    """Without what Xcode sets for the app whose build runs the script."""
    environment = os.environ.copy()
    if target.endswith("-apple-darwin"):
        for name in XCODE_SETTINGS:
            environment.pop(name, None)
        environment["PATH"] = os.pathsep.join(
            folder for folder in environment["PATH"].split(os.pathsep) if "/Contents/Developer/" not in folder
        )
    return environment


def place(built: Path, destination: Path) -> None:
    """Leaves an equal file alone, so that nothing that depends on it builds again."""
    if not destination.is_file() or not filecmp.cmp(built, destination, shallow=False):
        clone_or_copy(built, destination)


def write_licenses(manifest: Path, package: str, target: str, overrides: str, output: Path) -> None:
    subprocess.run(
        [sys.executable, str(ROOT / "scripts/release/generate-rust-license-inventory.py"),
         "--manifest", str(manifest), "--target", target, "--root", package,
         "--overrides", str(ROOT / "scripts/licenses" / f"{overrides}-license-overrides.json"),
         "--output-dir", str(output)],
        cwd=ROOT, check=True, stdout=subprocess.DEVNULL)
