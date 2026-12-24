from __future__ import annotations

import hashlib
import importlib.util
import io
import json
import sys
import tempfile
import unittest
from pathlib import Path
from unittest import mock

SCRIPT = Path(__file__).resolve().parents[1] / "release/generate-engine-feed.py"
VERSION = "156.0.8078.80-0.1.0"
PROGRAMS = {
    "mac-arm64": "Kodosi Browser.app",
    "linux-x64": "kodosi-browser/kodosi-browser",
    "windows-x64": "kodosi-browser/kodosi-browser.exe",
}


class EngineFeedTest(unittest.TestCase):
    """Every installed Kodosi downloads the browser that this feed names, if it matches the feed."""

    def setUp(self) -> None:
        spec = importlib.util.spec_from_file_location("generate_engine_feed", SCRIPT)
        self.script = importlib.util.module_from_spec(spec)
        spec.loader.exec_module(self.script)
        self.link = self.script.link_version()

    def package(self, folder: Path, platform: str, version: str = VERSION, link: int | None = None) -> Path:
        archive = folder / f"kodosi-browser-{version}-{platform}.tar.gz"
        archive.write_bytes(platform.encode())
        entry = {"version": version, "link": link or self.link, "platform": platform, "file": archive.name,
                 "program": PROGRAMS[platform], "sha256": hashlib.sha256(platform.encode()).hexdigest()}
        (folder / f"{archive.name}.json").write_text(json.dumps(entry), encoding="utf-8")
        return archive

    def packages(self) -> Path:
        folder = tempfile.TemporaryDirectory()
        self.addCleanup(folder.cleanup)
        for platform in PROGRAMS:
            self.package(Path(folder.name), platform)
        return Path(folder.name)

    def test_the_feed_names_each_package_by_its_download_and_its_hash(self) -> None:
        feed = self.script.feed(self.packages())
        self.assertEqual((feed["version"], feed["link"]), (VERSION, self.link))
        self.assertEqual(feed["engines"], {
            platform: {
                "url": f"https://github.com/johnkozaris/Kodosi/releases/download/browser-{VERSION}/"
                       f"kodosi-browser-{VERSION}-{platform}.tar.gz",
                "sha256": hashlib.sha256(platform.encode()).hexdigest(),
                "program": program,
            }
            for platform, program in PROGRAMS.items()
        })

    def test_packages_that_an_installed_app_would_refuse_get_no_feed(self) -> None:
        for why, change, words in (
            ("made again after its entry", lambda folder: self.package(folder, "linux-x64").write_bytes(b"new"), "made again"),
            ("not there", lambda folder: self.package(folder, "linux-x64").unlink(), "is missing"),
            ("another version", lambda folder: self.package(folder, "linux-x64", version="156.0.1-0.1.0"), "more than one version"),
            ("another link", lambda folder: [self.package(folder, name, link=1) for name in PROGRAMS], "expects link"),
            ("no Windows", lambda folder: [path.unlink() for path in folder.glob("*windows*")], "missing required platforms"),
        ):
            with self.subTest(why):
                folder = self.packages()
                change(folder)
                with (
                    mock.patch.object(sys, "argv", [str(SCRIPT), str(folder)]),
                    mock.patch.object(sys, "stdin", io.StringIO("key")),
                    mock.patch.object(self.script, "sign_update", side_effect=AssertionError("it would be signed")),
                    self.assertRaisesRegex(SystemExit, words),
                ):
                    self.script.main()
                self.assertFalse((folder / "engine.json").exists())


if __name__ == "__main__":
    unittest.main()
