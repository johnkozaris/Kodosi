// What the apps that draw a terminal of libghostty-vt themselves do alike with it: Android, Linux and Windows. The Mac
// and the iPhone draw with GhosttyKit.
#ifndef KODOSI_VT_H
#define KODOSI_VT_H

#include <stdbool.h>
#include <stddef.h>
#include <stdint.h>

#include <ghostty/vt.h>

#ifdef __cplusplus
extern "C" {
#endif

// How long a program may hold its picture back.
#define KODOSI_VT_HOLD_MILLIS 1000

// How much of its color faint text keeps, of 255.
#define KODOSI_VT_FAINT_ALPHA 160

typedef struct {
    bool light;
    size_t scrollback_lines;
    GhosttyCursorStyle cursor;
    bool cursor_blinks;
} KodosiVtSettings;

// Opens the terminal of a checkpoint with all of its history. After a failure, the caller still frees what is in
// `terminal`.
GhosttyResult kodosi_vt_restore(const uint8_t *snapshot, size_t size, bool console, GhosttyTerminal *terminal);

GhosttyResult kodosi_vt_configure(GhosttyTerminal terminal, const KodosiVtSettings *settings);

// Whether the wheel, or a finger, presses the arrow keys: the program fills the screen and hears no mouse, as less does.
bool kodosi_vt_wheel_presses_arrows(GhosttyTerminal terminal);

// Whether a program puts plain text on the clipboard under this type.
bool kodosi_vt_is_text(GhosttyString mime);

// Lines, blocks and prompt marks keep their color, because they join their neighbors.
bool kodosi_vt_is_graphic(uint32_t codepoint);

// The last answers of kodosi_vt_legible for one look. All zero at first.
#define KODOSI_VT_LEGIBLE_BITS 8
typedef struct {
    struct {
        uint32_t text;
        uint32_t background;
        uint32_t shown;
    } known[1u << KODOSI_VT_LEGIBLE_BITS];
} KodosiVtLegible;

// The color (ARGB) that text has on a background: its own, or black or white with the same alpha where that has too
// little contrast.
uint32_t kodosi_vt_legible(KodosiVtLegible *answers, double minimum_contrast, uint32_t text, uint32_t background);

#ifdef __cplusplus
}
#endif

#endif
