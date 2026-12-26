#!/usr/bin/env python3
"""Writes engine.json, the signed feed of Kodosi Browser, and engine.json.sig in a folder with the
packages that libs/browser/packaging/build-engine.py made for each platform. The feed names each package
by its download in the GitHub release browser-<version>. Sparkle's sign_update signs the feed
with the private updates key, which comes on standard input."""

from __future__ import annotations

import argparse
import json
import subprocess
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
sys.path.insert(0, str(ROOT / "libs/browser/packaging"))
from browser_package import file_sha256, link_version

REPOSITORY = "johnkozaris/Kodosi"
REQUIRED_PLATFORMS = ("mac-arm64", "linux-x64", "windows-x64")


def fail(message: str) -> None:
    raise SystemExit(f"generate-engine-feed: {message}")


def feed(folder: Path) -> dict:
    entries = [json.loads(path.read_text("utf-8")) for path in sorted(folder.glob("kodosi-browser-*.tar.gz.json"))]
    made = {(entry["version"], entry["link"]) for entry in entries}
    if len(made) != 1:
        fail(f"{folder} has no packages of Kodosi Browser, or some of more than one version")
    [(version, link)] = made
    if link != link_version():
        fail(f"the packages are for link {link}, but libs/browser expects link {link_version()}")
    for entry in entries:
        archive = folder / entry["file"]
        if not archive.is_file() or file_sha256(archive) != entry["sha256"]:
            fail(f"{archive.name} is missing, or was made again after its entry")
    engines = {
        entry["platform"]: {
            "url": f"https://github.com/{REPOSITORY}/releases/download/browser-{version}/{entry['file']}",
            "sha256": entry["sha256"],
            "program": entry["program"],
        }
        for entry in entries
    }
    if len(engines) != len(entries):
        fail(f"{folder} has two packages for one platform")
    return {"version": version, "link": link, "engines": engines}


def sign_update() -> Path:
    project = ROOT / "clients/macos/KodosiDesktop.xcodeproj"
    if not (project / "project.pbxproj").exists():
        subprocess.run([str(ROOT / "clients/macos/scripts/xcode-gen.sh")], stdin=subprocess.DEVNULL, check=True)
    packages = ROOT / "clients/macos/build/packages"
    subprocess.run(
        ["xcodebuild", "-resolvePackageDependencies", "-onlyUsePackageVersionsFromResolvedFile", "-project", str(project),
         "-scheme", "KodosiDesktop", "-clonedSourcePackagesDirPath", str(packages)],
        stdin=subprocess.DEVNULL, stdout=subprocess.DEVNULL, check=True,
    )
    return packages / "artifacts/sparkle/Sparkle/bin/sign_update"


def main() -> None:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("folder", type=Path, help="the folder with the packages and their .json entries")
    parser.add_argument(
        "--allow-partial", action="store_true", help="allow publishing without every primary desktop platform"
    )
    arguments = parser.parse_args()
    folder = arguments.folder
    if sys.stdin.isatty():
        fail("give the private updates key on standard input")
    built = feed(folder)
    missing = [platform for platform in REQUIRED_PLATFORMS if platform not in built["engines"]]
    if missing and not arguments.allow_partial:
        fail(f"missing required platforms: {', '.join(missing)}")
    path = folder / "engine.json"
    path.write_text(json.dumps(built, indent=2) + "\n", "utf-8")
    signature = subprocess.run(
        [str(sign_update()), "--ed-key-file", "-", "-p", "--disable-signing-warning", str(path)],
        stdin=sys.stdin, capture_output=True, text=True, check=True,
    ).stdout.strip()
    (folder / "engine.json.sig").write_text(signature + "\n", "utf-8")
    print(f"[*] Wrote the feed of Kodosi Browser in {path}")


if __name__ == "__main__":
    main()
