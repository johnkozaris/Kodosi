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

# This target reads no headers of the host, so every machine writes the same file.
"$tmp_dir/tool/bin/bindgen" "$header" \
  --disable-header-comment \
  --no-doc-comments \
  --output "$tmp_dir/bindings.rs" \
  --formatter rustfmt \
  --with-derive-default \
  --rust-target 1.82 \
  --allowlist-function '^(ghostty_focus_encode|ghostty_formatter_(format_buf|free|set|terminal_new)|ghostty_snapshot_(encode|decoder_(free|get|new_buf|next|ready|set))|ghostty_terminal_(compress|compression_activity|free|get|get_multi|grid_ref|new|resize|set|vt_write))$' \
  --allowlist-type '^(GhosttyAllocator|GhosttyClipboardContent|GhosttyGridRef|GhosttyHierarchicalContextAction|GhosttyPoint|GhosttyPointCoordinate|GhosttyPointTag|GhosttyPointValue|GhosttySelection|GhosttyTerminalHierarchicalContext|GhosttyClipboardLocation|GhosttyClipboardWrite|GhosttyClipboardWriteResult|GhosttyColorRgb|GhosttyColorScheme|GhosttyDeviceAttributes|GhosttyFocusEvent|GhosttyFormatter|GhosttyFormatterExtras|GhosttyFormatterFormat|GhosttyFormatterOption|GhosttySizeReportSize|GhosttySnapshotDecoder|GhosttySnapshotDecoderData|GhosttySnapshotDecoderOption|GhosttySnapshotDecoderProgressKind|GhosttyString|GhosttyTerminal|GhosttyTerminalCompressionMode|GhosttyTerminalCompressionResult|GhosttyTerminalData|GhosttyTerminalDesktopNotification|GhosttyTerminalModeConfig|GhosttyProgramStatusKind|GhosttyProgramStatusState|GhosttyTerminalOption|GhosttyTerminalProgramStatus|GhosttyTerminalProgressReport|GhosttyTerminalScreen|GhosttyWriter)$' \
  --allowlist-var '^(GHOSTTY_DA_CONFORMANCE_VT220|GHOSTTY_DA_DEVICE_TYPE_VT220|GHOSTTY_DA_FEATURE_(ANSI_COLOR|CLIPBOARD|SELECTIVE_ERASE)|GHOSTTY_FORMATTER_EXTRA_[A-Z_]+|Ghostty(BuildInfo_GHOSTTY_BUILD_INFO_OPTIMIZE|ClipboardLocation_GHOSTTY_CLIPBOARD_LOCATION_(PRIMARY|SELECTION|STANDARD)|ClipboardWriteResult_GHOSTTY_CLIPBOARD_WRITE_RESULT_(DENIED|INVALID_DATA|SUCCESS|UNSUPPORTED)|ColorScheme_GHOSTTY_COLOR_SCHEME_(DARK|LIGHT)|FocusEvent_GHOSTTY_FOCUS_(GAINED|LOST)|HierarchicalContextAction_GHOSTTY_HIERARCHICAL_CONTEXT_ACTION_(END|START)|PointTag_GHOSTTY_POINT_TAG_ACTIVE|FormatterFormat_GHOSTTY_FORMATTER_FORMAT_(PLAIN|VT)|OptimizeMode_GHOSTTY_OPTIMIZE_RELEASE_FAST|ProgramStatusKind_GHOSTTY_PROGRAM_STATUS_KIND_(AUTH|NONE|PERMISSION|QUESTION)|ProgramStatusState_GHOSTTY_PROGRAM_STATUS_STATE_(BLOCKED|CLEAR|DONE|ERROR|IDLE|WORKING)|TerminalProgressState_GHOSTTY_TERMINAL_PROGRESS_STATE_(ERROR|INDETERMINATE|PAUSE|REMOVE|SET)|Result_GHOSTTY_(INVALID_VALUE|IO_ERROR|LIMIT_EXCEEDED|NO_VALUE|OUT_OF_MEMORY|OUT_OF_SPACE|SUCCESS)|SnapshotDecoderData_GHOSTTY_SNAPSHOT_DECODER_DATA_(PROGRESS_KIND|SOURCE_OFFSET)|SnapshotDecoderOption_GHOSTTY_SNAPSHOT_DECODER_OPT_(KITTY_IMAGE_STORAGE_LIMIT|MAX_CONTINUATION_BYTES|RETAIN_CONTINUATION)|SnapshotDecoderProgressKind_GHOSTTY_SNAPSHOT_DECODER_PROGRESS_KIND_PAGE|TerminalCompressionMode_GHOSTTY_TERMINAL_COMPRESSION_MODE_INCREMENTAL|TerminalCompressionResult_GHOSTTY_TERMINAL_COMPRESSION_RESULT_(COMPLETE|PENDING|UNSUPPORTED)|TerminalData_GHOSTTY_TERMINAL_DATA_(ACTIVE_SCREEN|COLS|CURSOR_PENDING_WRAP|CURSOR_VISIBLE|CURSOR_X|CURSOR_Y|MODE|PWD|ROWS|TITLE|VT_PROCESSING_ERROR)|TerminalOption_GHOSTTY_TERMINAL_OPT_(BELL|CLIPBOARD_WRITE|COLOR_SCHEME|CONTINUATION_MAX_BYTES|DESKTOP_NOTIFICATION|DEVICE_ATTRIBUTES|GLYPH_PROTOCOL|KITTY_IMAGE_STORAGE_LIMIT|PROGRAM_STATUS|PROGRESS_REPORT|PWD_CHANGED|RESET|SCROLLBACK_MAX_BYTES|SCROLLBACK_MAX_LINES|TERMINFO_NAME|TITLE_CHANGED|TITLE_REPORT|USERDATA|WRITE_PTY|SIZE)|TerminalScreen_GHOSTTY_TERMINAL_SCREEN_(ALTERNATE|PRIMARY)))$' \
  -- "-I$include_dir" -target x86_64-pc-windows-msvc

# `GhosttyResult` has negative values and is an `int` everywhere. `lib.rs` gives the other enums their type.
sed '/^pub type GhosttyResult /!s/^\(pub type Ghostty[A-Za-z]* = \)::std::os::raw::c_int;$/\1Enum;/' \
  "$tmp_dir/bindings.rs" >"$crate_dir/src/bindings.rs"
rustfmt --edition 2024 "$crate_dir/src/bindings.rs"
