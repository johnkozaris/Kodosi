from __future__ import annotations

import hashlib
import io
import json
import os
import shutil
import subprocess
import sys
import tarfile
import tempfile
import unittest
import zipfile
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
SCRIPT = ROOT / "scripts/release/generate-update-site.py"
KEYRING = "clients/qt/packaging/linux/kodosi-archive-keyring.pgp"
LINK = "libs/browser/crate/src/link.rs"
COPIED = (
    "scripts/release/generate-update-site.py", "scripts/release/appinstaller-worker.js",
    "libs/browser/packaging/browser_package.py", LINK, "clients/qt/packaging/windows/Kodosi.cer", KEYRING,
)
VERSION = "1.2.3"
DOWNLOAD = f"https://github.com/johnkozaris/Kodosi/releases/download/v{VERSION}"


def debian_package() -> bytes:
    control = f"Package: kodosi\nVersion: {VERSION}\nArchitecture: amd64\nDescription: Kodosi\n".encode()
    packed = io.BytesIO()
    with tarfile.open(fileobj=packed, mode="w:gz") as archive:
        info = tarfile.TarInfo("./control")
        info.size = len(control)
        archive.addfile(info, io.BytesIO(control))
    result = b"!<arch>\n"
    for name, data in (("debian-binary", b"2.0\n"), ("control.tar.gz", packed.getvalue())):
        result += f"{name:<16}{0:<12}{0:<6}{0:<6}{'100644':<8}{len(data):<10}`\n".encode() + data + b"\n" * (len(data) % 2)
    return result


def windows_bundle() -> bytes:
    bundle, package = io.BytesIO(), io.BytesIO()
    with zipfile.ZipFile(package, "w") as inner:
        inner.writestr("Kodosi.appinstaller", "<AppInstaller/>")
    with zipfile.ZipFile(bundle, "w") as outer:
        outer.writestr("kodosi-x64.msix", package.getvalue())
    return bundle.getvalue()


class UpdateSiteTest(unittest.TestCase):
    """The site is what apt, Windows and the apps read, and only the published key may sign it."""

    def setUp(self) -> None:
        # The socket of gpg-agent needs a short path.
        folder = tempfile.TemporaryDirectory(prefix="kg", dir="/tmp" if os.name == "posix" else None)
        self.addCleanup(folder.cleanup)
        self.root = Path(folder.name)
        self.env = {**os.environ, "GNUPGHOME": str(self.root / "gpg")}
        (self.root / "gpg").mkdir(mode=0o700)
        self.addCleanup(subprocess.run, ["gpgconf", "--kill", "gpg-agent"], env=self.env, capture_output=True)
        self.keys = [self.key(name) for name in ("published", "other")]
        self.checkout = self.root / "checkout"
        for name in COPIED:
            (self.checkout / name).parent.mkdir(parents=True, exist_ok=True)
            shutil.copyfile(ROOT / name, self.checkout / name)
        exported = subprocess.check_output(["gpg", "--export", self.keys[0]], env=self.env)
        (self.checkout / KEYRING).write_bytes(exported)
        self.release = self.root / "release"
        self.files = {
            f"Kodosi-{VERSION}.dmg": b"disk image",
            f"kodosi_{VERSION}_amd64.deb": debian_package(),
            f"kodosi-{VERSION}-linux-x86_64.tar.gz": b"archive",
            f"kodosi-bin-{VERSION}-1-x86_64.pkg.tar.zst": b"arch package",
            f"kodosi-{VERSION}-android-arm64.apk": b"android package",
            f"Kodosi-{VERSION}.msixbundle": windows_bundle(),
        }
        self.release.mkdir()
        for name, data in self.files.items():
            (self.release / name).write_bytes(data)
        self.link = (ROOT / LINK).read_text("utf-8").partition("VERSION: u32 = ")[2].partition(";")[0]
        self.feed = {"engine.json": f'{{"link": {self.link}}}', "engine.json.sig": "signature", "appcast.xml": "<rss/>"}
        for name, text in self.feed.items():
            (self.root / name).write_text(text, encoding="utf-8")

    def key(self, name: str) -> str:
        subprocess.run(
            ["gpg", "--batch", "--pinentry-mode", "loopback", "--passphrase", "", "--quick-gen-key", name, "ed25519", "sign"],
            env=self.env, check=True, capture_output=True,
        )
        listed = subprocess.check_output(["gpg", "--batch", "--with-colons", "--list-secret-keys", name], env=self.env, text=True)
        return next(line.split(":")[9] for line in listed.splitlines() if line.startswith("fpr:"))

    def generate(self, site: Path, key: str) -> subprocess.CompletedProcess[bytes]:
        return subprocess.run(
            [sys.executable, self.checkout / SCRIPT.relative_to(ROOT), self.release, site, "--version", VERSION,
             "--appcast", self.root / "appcast.xml", "--browser", self.root, "--sign", key],
            capture_output=True, env=self.env,
        )

    def signed(self, *files: Path) -> bool:
        checked = subprocess.run(["gpgv", "--keyring", self.checkout / KEYRING, *files], env=self.env, capture_output=True)
        return checked.returncode == 0

    def test_the_site_says_where_everything_is_and_only_the_published_key_signs_it(self) -> None:
        site = self.root / "site"
        result = self.generate(site, self.keys[0])
        self.assertEqual(result.returncode, 0, result.stderr)
        packages = (site / "apt/dists/stable/main/binary-amd64/Packages").read_bytes()
        self.assertIn(f"Filename: pool/{VERSION}/kodosi_{VERSION}_amd64.deb".encode(), packages)
        index = (site / "apt/dists/stable/Release").read_text(encoding="utf-8")
        self.assertIn(f" {hashlib.sha256(packages).hexdigest()} {len(packages)} main/binary-amd64/Packages\n", index)
        redirects = (site / "_redirects").read_text(encoding="utf-8")
        for platform, name in (("macos", f"Kodosi-{VERSION}.dmg"), ("windows", f"Kodosi-{VERSION}.msixbundle")):
            self.assertIn(f"/download/{platform} {DOWNLOAD}/{name} 302\n", redirects)
        listing = json.loads((site / "release.json").read_text(encoding="utf-8"))
        self.assertEqual(listing["files"]["linux"]["url"], f"{DOWNLOAD}/kodosi_{VERSION}_amd64.deb")
        self.assertEqual((site / "windows/Kodosi.appinstaller").read_text(encoding="utf-8"), "<AppInstaller/>")
        self.assertEqual((site / "macos/appcast.xml").read_text(encoding="utf-8"), self.feed["appcast.xml"])
        self.assertEqual((site / f"browser/{self.link}/engine.json").read_text(encoding="utf-8"), self.feed["engine.json"])

        sums, signature = self.release / "SHA256SUMS", self.release / "SHA256SUMS.asc"
        listed = dict(reversed(line.split("  ")) for line in sums.read_text(encoding="utf-8").splitlines())
        self.assertEqual(listed, {name: hashlib.sha256(data).hexdigest() for name, data in self.files.items()})
        self.assertTrue(self.signed(signature, sums))
        self.assertTrue(self.signed(site / "apt/dists/stable/InRelease"))

        published = (sums.read_bytes(), signature.read_bytes())
        self.assertNotEqual(self.generate(self.root / "rejected", self.keys[1]).returncode, 0)
        self.assertFalse((self.root / "rejected").exists())
        self.assertEqual((sums.read_bytes(), signature.read_bytes()), published)


if __name__ == "__main__":
    unittest.main()
