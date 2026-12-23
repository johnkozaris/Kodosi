#!/bin/sh
set -eu

crate_dir=$(CDPATH= cd -- "$(dirname -- "$0")" && pwd)
KODOSI_GHOSTTY_DIR=${KODOSI_GHOSTTY_DIR:-"$crate_dir/../../../third_party/ghostty"}
include_dir="$KODOSI_GHOSTTY_DIR/Vendor/GhosttyVt/macos-arm64/include"
header="$include_dir/ghostty/vt.h"
tmp_dir=$(mktemp -d "${TMPDIR:-/tmp}/kodosi-bindgen.XXXXXX")
trap 'rm -rf "$tmp_dir"' EXIT HUP INT TERM

[ -f "$header" ] || {
  printf 'missing authoritative VT header: %s\n' "$header" >&2
  exit 1
}

cargo install \
  --quiet \
  --root "$tmp_dir/tool" \
  --version 0.73.2 \
  bindgen-cli

# The types of these functions come with them. The others go through untyped pointers.
functions='ghostty_(formatter_(format_buf|free|set|terminal_new)|snapshot_(encode|decoder_(free|get|new_buf|next|ready|set))|terminal_(compress|compression_activity|free|get|grid_ref|new|resize|set|vt_write))'
types='Ghostty(Clipboard(Content|Write|WriteReply|WriteResult)|Color(Rgb|Scheme)|DeviceAttributes|Formatter(Extras|Format)|HierarchicalContextAction|ProgramStatus(Kind|State)|Selection|SizeReportSize|SnapshotDecoderProgressKind|String|Terminal(DesktopNotification|HierarchicalContext|ModeConfig|ProgramStatus|ProgressReport|Screen))'
constants='GHOSTTY_(DA_(CONFORMANCE_VT220|DEVICE_TYPE_VT220|FEATURE_(ANSI_COLOR|CLIPBOARD|SELECTIVE_ERASE))|FORMATTER_EXTRA_(CURSOR|HYPERLINK|STYLE))'

# This target reads no headers of the host, so every machine writes the same file.
"$tmp_dir/tool/bin/bindgen" "$header" \
  --disable-header-comment \
  --no-doc-comments \
  --output "$tmp_dir/bindings.rs" \
  --formatter rustfmt \
  --with-derive-default \
  --rust-target 1.82 \
  --allowlist-function "$functions" \
  --allowlist-type "$types" \
  --allowlist-var "$constants" \
  -- "-I$include_dir" -target x86_64-pc-windows-msvc

# `GhosttyResult` has negative values and is an `int` everywhere. `lib.rs` gives the other enums their type.
sed '/^pub type GhosttyResult /!s/^\(pub type Ghostty[A-Za-z]* = \)::std::os::raw::c_int;$/\1Enum;/' \
  "$tmp_dir/bindings.rs" >"$crate_dir/src/bindings.rs"
rustfmt --edition 2024 "$crate_dir/src/bindings.rs"
