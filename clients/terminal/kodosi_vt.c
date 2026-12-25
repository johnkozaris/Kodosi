#include "kodosi_vt.h"

#include <string.h>

#include "kodosi_runtime.h"

// Makes the call only while everything before it succeeded.
#define THEN(call)                                      \
    do {                                                \
        if (result == GHOSTTY_SUCCESS) result = (call); \
    } while (0)

// Reads the history of a snapshot to its end. A snapshot without history may end before it says so.
static GhosttyResult restore_history(GhosttySnapshotDecoder decoder, size_t size) {
    bool history = false;
    for (;;) {
        size_t consumed = 0;
        GhosttyResult result =
            ghostty_snapshot_decoder_get(decoder, GHOSTTY_SNAPSHOT_DECODER_DATA_SOURCE_OFFSET, &consumed);
        if (result != GHOSTTY_SUCCESS || (!history && consumed == size)) return result;
        result = ghostty_snapshot_decoder_next(decoder);
        if (result == GHOSTTY_NO_VALUE) {
            result = ghostty_snapshot_decoder_get(decoder, GHOSTTY_SNAPSHOT_DECODER_DATA_SOURCE_OFFSET, &consumed);
            return result == GHOSTTY_SUCCESS && consumed != size ? GHOSTTY_INVALID_VALUE : result;
        }
        GhosttySnapshotDecoderProgressKind kind;
        THEN(ghostty_snapshot_decoder_get(decoder, GHOSTTY_SNAPSHOT_DECODER_DATA_PROGRESS_KIND, &kind));
        if (result != GHOSTTY_SUCCESS) return result;
        history = history || kind == GHOSTTY_SNAPSHOT_DECODER_PROGRESS_KIND_PAGE;
    }
}

GhosttyResult kodosi_vt_restore(const uint8_t *snapshot, size_t size, bool console, GhosttyTerminal *terminal) {
    const bool compress = true;
    const bool glyphs = false;
    const bool pull_scrollback = !console;
    const uint64_t image_bytes = KODOSI_TERMINAL_IMAGE_STORAGE_MAX_BYTES;
    GhosttySnapshotDecoder decoder = NULL;
    GhosttyResult result = ghostty_snapshot_decoder_new_buf(NULL, &decoder, snapshot, size);
    THEN(ghostty_snapshot_decoder_set(decoder, GHOSTTY_SNAPSHOT_DECODER_OPT_COMPRESS_HISTORY, &compress));
    THEN(ghostty_snapshot_decoder_set(decoder, GHOSTTY_SNAPSHOT_DECODER_OPT_KITTY_IMAGE_STORAGE_LIMIT, &image_bytes));
    THEN(ghostty_snapshot_decoder_ready(decoder, terminal));
    THEN(restore_history(decoder, size));
    THEN(ghostty_terminal_set(*terminal, GHOSTTY_TERMINAL_OPT_KITTY_IMAGE_STORAGE_LIMIT, &image_bytes));
    THEN(ghostty_terminal_set(*terminal, GHOSTTY_TERMINAL_OPT_GLYPH_PROTOCOL, &glyphs));
    THEN(ghostty_terminal_set(*terminal, GHOSTTY_TERMINAL_OPT_RESIZE_PULL_SCROLLBACK, &pull_scrollback));
    ghostty_snapshot_decoder_free(decoder);
    return result;
}

static GhosttyColorRgb channels(uint32_t color) {
    GhosttyColorRgb split;
    split.r = (uint8_t)(color >> 16);
    split.g = (uint8_t)(color >> 8);
    split.b = (uint8_t)color;
    return split;
}

GhosttyResult kodosi_vt_configure(GhosttyTerminal terminal, const KodosiVtSettings *settings) {
    const kodosi_terminal_colors_t look = kodosi_terminal_colors(settings->light);
    const GhosttyColorRgb foreground = channels(look.foreground);
    const GhosttyColorRgb background = channels(look.background);
    const GhosttyColorRgb cursor = channels(look.cursor);
    const size_t scrollback_bytes = kodosi_terminal_scrollback_bytes(settings->scrollback_lines);
    GhosttyColorRgb palette[256];
    GhosttyResult result = ghostty_terminal_get(terminal, GHOSTTY_TERMINAL_DATA_COLOR_PALETTE_DEFAULT, palette);
    for (size_t index = 0; index < sizeof(look.ansi) / sizeof(*look.ansi); index++) {
        palette[index] = channels(look.ansi[index]);
    }
    THEN(ghostty_terminal_set(terminal, GHOSTTY_TERMINAL_OPT_COLOR_PALETTE, palette));
    THEN(ghostty_terminal_set(terminal, GHOSTTY_TERMINAL_OPT_COLOR_FOREGROUND, &foreground));
    THEN(ghostty_terminal_set(terminal, GHOSTTY_TERMINAL_OPT_COLOR_BACKGROUND, &background));
    THEN(ghostty_terminal_set(terminal, GHOSTTY_TERMINAL_OPT_COLOR_CURSOR, &cursor));
    THEN(ghostty_terminal_set(terminal, GHOSTTY_TERMINAL_OPT_DEFAULT_CURSOR_STYLE, &settings->cursor));
    THEN(ghostty_terminal_set(terminal, GHOSTTY_TERMINAL_OPT_DEFAULT_CURSOR_BLINK, &settings->cursor_blinks));
    THEN(ghostty_terminal_set(terminal, GHOSTTY_TERMINAL_OPT_SCROLLBACK_MAX_BYTES, &scrollback_bytes));
    THEN(ghostty_terminal_set(terminal, GHOSTTY_TERMINAL_OPT_SCROLLBACK_MAX_LINES, &settings->scrollback_lines));
    return result;
}

bool kodosi_vt_wheel_presses_arrows(GhosttyTerminal terminal) {
    GhosttyTerminalScreen screen = GHOSTTY_TERMINAL_SCREEN_PRIMARY;
    GhosttyTerminalModeConfig presses = {.mode = GHOSTTY_MODE_MOUSE_ALTERNATE_SCROLL, .value = false};
    bool hears_mouse = false;
    GhosttyResult result = ghostty_terminal_get(terminal, GHOSTTY_TERMINAL_DATA_ACTIVE_SCREEN, &screen);
    THEN(ghostty_terminal_get(terminal, GHOSTTY_TERMINAL_DATA_MODE, &presses));
    THEN(ghostty_terminal_get(terminal, GHOSTTY_TERMINAL_DATA_MOUSE_TRACKING, &hears_mouse));
    return result == GHOSTTY_SUCCESS && screen == GHOSTTY_TERMINAL_SCREEN_ALTERNATE && presses.value && !hears_mouse;
}

bool kodosi_vt_is_text(GhosttyString mime) {
    static const char *const types[] = {"text/plain", "text/plain;charset=utf-8", "UTF8_STRING", "TEXT", "STRING"};
    for (size_t index = 0; index < sizeof(types) / sizeof(*types); index++) {
        if (mime.len == strlen(types[index]) && memcmp(mime.ptr, types[index], mime.len) == 0) return true;
    }
    return false;
}

bool kodosi_vt_is_graphic(uint32_t codepoint) {
    return (codepoint >= 0x2500 && codepoint <= 0x259F) || (codepoint >= 0xE0B0 && codepoint <= 0xE0D7) ||
           (codepoint >= 0x1CC00 && codepoint <= 0x1CEBF) || (codepoint >= 0x1FB00 && codepoint <= 0x1FBFF);
}

uint32_t kodosi_vt_legible(KodosiVtLegible *answers, double minimum_contrast, uint32_t text, uint32_t background) {
    const uint32_t hash = (text * 0x9E3779B1u) ^ (background * 0x85EBCA77u);
    const size_t place = hash >> (32 - KODOSI_VT_LEGIBLE_BITS);
    if (answers->known[place].text != text || answers->known[place].background != background) {
        const GhosttyColorRgb behind = channels(background);
        const GhosttyColorRgb own = channels(text);
        const GhosttyColorRgb white = channels(0xFFFFFF);
        const GhosttyColorRgb black = channels(0);
        uint32_t shown = text;
        if (ghostty_color_contrast(&own, &behind) < minimum_contrast) {
            shown &= 0xFF000000u;
            if (ghostty_color_contrast(&white, &behind) > ghostty_color_contrast(&black, &behind)) shown |= 0xFFFFFFu;
        }
        answers->known[place].text = text;
        answers->known[place].background = background;
        answers->known[place].shown = shown;
    }
    return answers->known[place].shown;
}
