"""Package metadata shared by the browser builder and release feeds."""

from __future__ import annotations

import hashlib
import re
from pathlib import Path


def link_version() -> int:
    source = Path(__file__).resolve().parents[1] / "crate/src/link.rs"
    versions = re.findall(r"^pub const VERSION:\s*u32\s*=\s*(\d+)\s*;$", source.read_text("utf-8"), re.MULTILINE)
    if len(versions) != 1:
        raise SystemExit(f"expected a single VERSION in {source}")
    return int(versions[0])


def file_sha256(path: Path) -> str:
    with path.open("rb") as file:
        return hashlib.file_digest(file, "sha256").hexdigest()
