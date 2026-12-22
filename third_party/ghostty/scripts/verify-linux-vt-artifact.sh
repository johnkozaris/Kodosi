#!/bin/bash

set -euo pipefail

# shellcheck source=vendor-root.sh
source "$(dirname "$0")/vendor-root.sh"
VENDOR_ROOT=$(vendor_root "$@")

cd "$(dirname "$0")/.."

ROOT_DIR=$(pwd)
# shellcheck disable=SC1091
source LinuxVtBuild.env
ARTIFACT_ROOT="$VENDOR_ROOT/GhosttyVt/$GHOSTTY_LINUX_VT_LAYOUT"

if [ ! -d "$ARTIFACT_ROOT" ]; then
    echo "[!] Linux Ghostty VT artifact is missing: $ARTIFACT_ROOT" >&2
    exit 1
fi

ARCHIVE="$ARTIFACT_ROOT/lib/libghostty-vt.a"
HEADERS="$ARTIFACT_ROOT/include"
for path in \
    "$ARCHIVE" \
    "$HEADERS/ghostty/vt.h" \
    "$HEADERS/ghostty/vt/snapshot.h" \
    "$ARTIFACT_ROOT/symbols/strong.txt"; do
    if [ ! -f "$path" ]; then
        echo "[!] incomplete Linux Ghostty VT artifact: $path" >&2
        exit 1
    fi
done
if [ "$(find "$ARTIFACT_ROOT/lib" -type f | wc -l | tr -d ' ')" != 1 ]; then
    echo "[!] the Linux Ghostty VT artifact holds only its static archive" >&2
    exit 1
fi
if readelf -S "$ARCHIVE" | grep -F '.debug_' >/dev/null; then
    echo "[!] Linux Ghostty VT archive retains debug sections" >&2
    exit 1
fi
if strings "$ARCHIVE" | grep -F "$ROOT_DIR" >/dev/null; then
    echo "[!] Linux Ghostty VT archive embeds the build repository path" >&2
    exit 1
fi

python3 - "$HEADERS/ghostty" "$ARTIFACT_ROOT/symbols/strong.txt" <<'PY'
import re
import sys
from pathlib import Path

headers = Path(sys.argv[1])
defined = set(Path(sys.argv[2]).read_text().split())
text = "\n".join(path.read_text() for path in headers.rglob("*.h"))
text = re.sub(r"/\*.*?\*/", "", text, flags=re.S)
text = re.sub(r"//.*", "", text)
declared = set(
    re.findall(
        r"\bGHOSTTY_API\b[^;{}]*?\b(ghostty_[A-Za-z0-9_]+)\s*\(",
        text,
        flags=re.S,
    )
)
declared -= {
    "ghostty_wasm_alloc",
    "ghostty_wasm_alloc_opaque",
    "ghostty_wasm_free",
    "ghostty_wasm_free_opaque",
    "ghostty_wasm_take_opaque",
}
if missing := sorted(declared - defined):
    raise SystemExit(f"[!] Linux Ghostty VT archive lacks functions of its headers: {missing}")
PY

TMP_DIR=$(mktemp -d "${TMPDIR:-/tmp}/kodosi-ghostty-linux-verify.XXXXXX")
trap 'rm -rf "$TMP_DIR"' EXIT

cat > "$TMP_DIR/probe.c" <<'C'
#define GHOSTTY_STATIC
#include <ghostty/vt.h>

#include <stdlib.h>

int main(void) {
    GhosttyTerminal source = NULL;
    if (ghostty_terminal_new(NULL, &source, 80, 24) != GHOSTTY_SUCCESS) return 1;

    static const uint8_t payload[] = "hello\r\n";
    ghostty_terminal_vt_write(source, payload, sizeof(payload) - 1);

    uint8_t* snapshot = NULL;
    size_t snapshot_len = 0;
    if (ghostty_snapshot_encode_alloc(source, NULL, &snapshot, &snapshot_len) != GHOSTTY_SUCCESS)
        return 2;
    if (snapshot == NULL || snapshot_len == 0) return 3;

    GhosttySnapshotDecoder decoder = NULL;
    if (ghostty_snapshot_decoder_new_buf(NULL, &decoder, snapshot, snapshot_len) != GHOSTTY_SUCCESS)
        return 4;
    GhosttyTerminal restored = NULL;
    if (ghostty_snapshot_decoder_decode(decoder, &restored) != GHOSTTY_SUCCESS) return 5;
    size_t consumed = 0;
    if (ghostty_snapshot_decoder_get(
            decoder,
            GHOSTTY_SNAPSHOT_DECODER_DATA_SOURCE_OFFSET,
            &consumed) != GHOSTTY_SUCCESS ||
        consumed != snapshot_len) return 6;
    uint16_t cursor_y = 0;
    if (ghostty_terminal_get(restored, GHOSTTY_TERMINAL_DATA_CURSOR_Y, &cursor_y) != GHOSTTY_SUCCESS ||
        cursor_y != 1) return 7;

    ghostty_snapshot_decoder_free(decoder);
    ghostty_free(NULL, snapshot, snapshot_len);
    ghostty_terminal_free(restored);
    ghostty_terminal_free(source);
    return 0;
}
C

cc -std=c11 -Wall -Wextra -Werror -I"$HEADERS" \
    "$TMP_DIR/probe.c" "$ARCHIVE" -o "$TMP_DIR/probe-c"
c++ -std=c++23 -Wall -Wextra -Werror -x c++ -I"$HEADERS" \
    "$TMP_DIR/probe.c" -x none "$ARCHIVE" -o "$TMP_DIR/probe-cxx"
"$TMP_DIR/probe-c"
"$TMP_DIR/probe-cxx"

echo "[*] verified Linux Ghostty VT artifact and snapshot round trip"
