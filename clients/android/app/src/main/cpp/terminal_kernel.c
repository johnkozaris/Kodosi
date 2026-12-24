#include <ctype.h>
#include <android/bitmap.h>
#include <jni.h>
#include <pthread.h>
#include <stdbool.h>
#include <stdint.h>
#include <stdlib.h>
#include <string.h>
#include <time.h>

#include <ghostty/vt.h>

#include "kodosi_runtime.h"

// A function of TerminalKernel.
#define NATIVE(result, name, ...) \
    JNIEXPORT result JNICALL Java_com_kodosi_mobile_terminal_TerminalKernel_native##name( \
        __attribute__((unused)) JNIEnv *env, __attribute__((unused)) jclass type, ##__VA_ARGS__)

enum {
    KERNEL_OK = 0,
    KERNEL_NOT_READY = 1,
    KERNEL_OUT_OF_ORDER = 2,
    KERNEL_REJECTED = 3,
};

enum {
    KEY_ENTER,
    KEY_BACKSPACE,
    KEY_TAB,
    KEY_ESCAPE,
    KEY_UP,
    KEY_DOWN,
    KEY_LEFT,
    KEY_RIGHT,
    KEY_HOME,
    KEY_END,
    KEY_PAGE_UP,
    KEY_PAGE_DOWN,
    KEY_DELETE,
    KEY_CHARACTER,
};

enum {
    MOD_SHIFT = 1,
    MOD_CONTROL = 2,
    MOD_ALT = 4,
};

enum {
    CELL_BOLD = 1 << 0,
    CELL_ITALIC = 1 << 1,
    CELL_UNDERLINE = 1 << 2,
    CELL_STRIKETHROUGH = 1 << 3,
    CELL_OVERLINE = 1 << 4,
    CELL_REVERSED = 1 << 15,
};

enum {
    ROW_WRAPS = 1 << 0,
    ROW_CONTINUES = 1 << 1,
    ROW_CHANGED = 1 << 2,
};

#define FRAME_HEADER_BYTES 28
#define CELL_BYTES 12
#define MAX_GRAPHEME_BYTES 255
#define MAX_VISIBLE_CELLS 1048576
#define SCROLLBACK_LINES 10000
#define SCROLLBACK_BYTES (46u * 512u * 1024u)
#define CONTRAST_BITS 8

typedef struct {
    uint32_t foreground;
    uint32_t background;
    uint32_t shown;
} Contrast;

// TerminalKernel.kt makes one call at a time.
typedef struct {
    GhosttyTerminal terminal;
    GhosttyRenderState render;
    GhosttyKeyEncoder keys;
    GhosttyMouseEncoder mouse;
    uint64_t next_sequence;
    bool admitted;
    bool light;
    Contrast contrast[1u << CONTRAST_BITS];
    uint8_t *clipboard;
    size_t clipboard_len;
    uint8_t clipboard_kind;
    bool clipboard_read;
    int64_t held_since;
} Kernel;

// Makes the call only while everything before it succeeded.
#define THEN(call)                                      \
    do {                                                \
        if (result == GHOSTTY_SUCCESS) result = (call); \
    } while (0)

static JavaVM *java_vm;
static jclass kernel_class;
static jmethodID decode_png_method;
static pthread_mutex_t platform_lock = PTHREAD_MUTEX_INITIALIZER;

static bool decode_png(void *userdata, const GhosttyAllocator *allocator,
                       const uint8_t *data, size_t length, GhosttySysImage *out) {
    (void)userdata;
    JNIEnv *env = NULL;
    if (java_vm == NULL || length > KODOSI_TERMINAL_IMAGE_STORAGE_MAX_BYTES ||
        (*java_vm)->GetEnv(java_vm, (void **)&env, JNI_VERSION_1_6) != JNI_OK) {
        return false;
    }
    jbyteArray encoded = (*env)->NewByteArray(env, (jsize)length);
    if (encoded == NULL) {
        (*env)->ExceptionClear(env);
        return false;
    }
    (*env)->SetByteArrayRegion(env, encoded, 0, (jsize)length, (const jbyte *)data);
    jobject bitmap = (*env)->CallStaticObjectMethod(env, kernel_class, decode_png_method, encoded);
    (*env)->DeleteLocalRef(env, encoded);
    if ((*env)->ExceptionCheck(env)) {
        (*env)->ExceptionClear(env);
        return false;
    }
    if (bitmap == NULL) return false;
    AndroidBitmapInfo info;
    void *pixels = NULL;
    bool success = false;
    if (AndroidBitmap_getInfo(env, bitmap, &info) == ANDROID_BITMAP_RESULT_SUCCESS &&
        info.format == ANDROID_BITMAP_FORMAT_RGBA_8888 &&
        (uint64_t)info.width * info.height * 4 <= KODOSI_TERMINAL_IMAGE_STORAGE_MAX_BYTES &&
        AndroidBitmap_lockPixels(env, bitmap, &pixels) == ANDROID_BITMAP_RESULT_SUCCESS) {
        size_t bytes = (size_t)info.width * info.height * 4;
        uint8_t *copy = ghostty_alloc(allocator, bytes);
        if (copy != NULL) {
            for (uint32_t y = 0; y < info.height; y++) {
                memcpy(copy + (size_t)y * info.width * 4, (uint8_t *)pixels + (size_t)y * info.stride, (size_t)info.width * 4);
            }
            *out = (GhosttySysImage){.width = info.width, .height = info.height, .data = copy, .data_len = bytes};
            success = true;
        }
        AndroidBitmap_unlockPixels(env, bitmap);
    }
    (*env)->DeleteLocalRef(env, bitmap);
    return success;
}

static bool mime_is(GhosttyString mime, const char *name) {
    return mime.len == strlen(name) && memcmp(mime.ptr, name, mime.len) == 0;
}

static void clipboard_write(GhosttyTerminal terminal, void *userdata, const GhosttyClipboardWrite *write) {
    (void)terminal;
    Kernel *kernel = userdata;
    if (write == NULL || write->reply == NULL) return;
    uint8_t kind = write->contents_len == 0 ? 4 : 0;
    const GhosttyString *data = NULL;
    for (size_t i = 0; i < write->contents_len; i++) {
        const GhosttyClipboardContent *part = &write->contents[i];
        if (mime_is(part->mime, "text/plain") || mime_is(part->mime, "text/plain;charset=utf-8") ||
            mime_is(part->mime, "UTF8_STRING") || mime_is(part->mime, "TEXT") || mime_is(part->mime, "STRING")) {
            kind = 1;
            data = &part->data;
            break;
        }
        if (mime_is(part->mime, "image/png")) {
            kind = 2;
            data = &part->data;
        } else if (mime_is(part->mime, "text/html") && kind == 0) {
            kind = 3;
            data = &part->data;
        }
    }
    GhosttyClipboardWriteReply reply = {.size = sizeof(reply),
        .result = GHOSTTY_CLIPBOARD_WRITE_RESULT_UNSUPPORTED};
    size_t length = data != NULL ? data->len : 0;
    if (kind != 0 && length <= KODOSI_TERMINAL_IMAGE_STORAGE_MAX_BYTES) {
        uint8_t *copy = malloc(length + 1);
        if (copy != NULL) {
            if (length != 0) memcpy(copy, data->ptr, length);
            free(kernel->clipboard);
            kernel->clipboard = copy;
            kernel->clipboard_len = length;
            kernel->clipboard_kind = kind;
            reply.result = GHOSTTY_CLIPBOARD_WRITE_RESULT_SUCCESS;
        } else {
            reply.result = GHOSTTY_CLIPBOARD_WRITE_RESULT_IO_ERROR;
        }
    }
    write->reply(write, &reply);
}

static int64_t monotonic_millis(void) {
    struct timespec now;
    clock_gettime(CLOCK_MONOTONIC, &now);
    return (int64_t)now.tv_sec * 1000 + now.tv_nsec / 1000000;
}

static void render_hold(GhosttyTerminal terminal, void *userdata, bool held) {
    (void)terminal;
    Kernel *kernel = userdata;
    if (!held) {
        kernel->held_since = 0;
    } else if (kernel->held_since == 0) {
        kernel->held_since = monotonic_millis();
    }
}

static void clipboard_read(GhosttyTerminal terminal, void *userdata, const GhosttyClipboardRead *read) {
    (void)terminal;
    Kernel *kernel = userdata;
    if (read != NULL && read->protocol == GHOSTTY_CLIPBOARD_PROTOCOL_OSC_52) {
        kernel->clipboard_read = true;
    }
}

typedef struct {
    GhosttyColorRgb foreground;
    GhosttyColorRgb background;
    GhosttyColorRgb cursor;
    GhosttyColorRgb ansi[16];
    uint32_t selection_background;
    uint32_t selection_foreground;
    double minimum_contrast;
} Look;

static const Look DARK = {
    .foreground = {0xe8, 0xe1, 0xd9},
    .background = {0x0d, 0x0b, 0x09},
    .cursor = {0xcc, 0x7a, 0x45},
    .ansi = {
        {0x1a, 0x16, 0x13}, {0xc4, 0x40, 0x40}, {0x52, 0xb3, 0x6b}, {0xc4, 0x99, 0x3d},
        {0x5d, 0x8e, 0xc7}, {0xb0, 0x6d, 0xba}, {0x5d, 0xaf, 0xa6}, {0xc4, 0xb8, 0xa8},
        {0x8c, 0x7a, 0x6f}, {0xd6, 0x60, 0x60}, {0x6d, 0xcc, 0x85}, {0xd6, 0xb3, 0x5d},
        {0x7d, 0xaa, 0xd9}, {0xc8, 0x8d, 0xd0}, {0x7d, 0xc7, 0xbe}, {0xe8, 0xe1, 0xd9},
    },
    .selection_background = 0xFF5C3825u,
    .selection_foreground = 0xFFE8E1D9u,
    .minimum_contrast = 1.1,
};

static const Look LIGHT = {
    .foreground = {0x2a, 0x1d, 0x15},
    .background = {0xfa, 0xf6, 0xee},
    .cursor = {0xb8, 0x5a, 0x26},
    .ansi = {
        {0x2a, 0x1d, 0x15}, {0xb2, 0x3a, 0x32}, {0x2f, 0x7d, 0x54}, {0x7e, 0x5e, 0x12},
        {0x2e, 0x64, 0xa8}, {0x8f, 0x3f, 0x9c}, {0x1f, 0x7a, 0x74}, {0x7d, 0x6b, 0x5f},
        {0x5e, 0x4d, 0x42}, {0xc4, 0x45, 0x3b}, {0x3a, 0x8f, 0x60}, {0x94, 0x70, 0x1a},
        {0x3a, 0x74, 0xbe}, {0xa2, 0x4d, 0xb0}, {0x2a, 0x8f, 0x88}, {0x9a, 0x87, 0x78},
    },
    .selection_background = 0xFFF0DFCBu,
    .selection_foreground = 0xFF2A1D15u,
    .minimum_contrast = 3.0,
};

static const GhosttyColorRgb WHITE = {0xff, 0xff, 0xff};
static const GhosttyColorRgb BLACK = {0x00, 0x00, 0x00};

static const Look *look_of(bool light) {
    return light ? &LIGHT : &DARK;
}

static Kernel *kernel_of(jlong handle) {
    return (Kernel *)(intptr_t)handle;
}

static uint32_t rgb(GhosttyColorRgb color) {
    return 0xFF000000u | ((uint32_t)color.r << 16) | ((uint32_t)color.g << 8) | color.b;
}

static GhosttyColorRgb channels(uint32_t color) {
    return (GhosttyColorRgb){.r = (uint8_t)(color >> 16), .g = (uint8_t)(color >> 8), .b = (uint8_t)color};
}

static uint32_t contrasted(Kernel *kernel, double minimum, uint32_t foreground, uint32_t background) {
    uint32_t key = (foreground * 0x9E3779B1u) ^ (background * 0x85EBCA77u);
    Contrast *known = &kernel->contrast[key >> (32 - CONTRAST_BITS)];
    if (known->foreground != foreground || known->background != background) {
        const GhosttyColorRgb fg = channels(foreground);
        const GhosttyColorRgb bg = channels(background);
        uint32_t shown = foreground;
        if (ghostty_color_contrast(&fg, &bg) < minimum) {
            const uint32_t legible =
                ghostty_color_contrast(&WHITE, &bg) > ghostty_color_contrast(&BLACK, &bg) ? 0x00FFFFFFu : 0;
            shown = legible | (foreground & 0xFF000000u);
        }
        *known = (Contrast){.foreground = foreground, .background = background, .shown = shown};
    }
    return known->shown;
}

static bool graphic(uint32_t codepoint) {
    return (codepoint >= 0x2500 && codepoint <= 0x259F) || (codepoint >= 0x1FB00 && codepoint <= 0x1FBFF) ||
           (codepoint >= 0x1CC00 && codepoint <= 0x1CEBF) || (codepoint >= 0xE0B0 && codepoint <= 0xE0D7);
}

static void put16(uint8_t *at, uint16_t value) {
    at[0] = (uint8_t)value;
    at[1] = (uint8_t)(value >> 8);
}

static void put32(uint8_t *at, uint32_t value) {
    put16(at, (uint16_t)value);
    put16(at + 2, (uint16_t)(value >> 16));
}

static void put64(uint8_t *at, uint64_t value) {
    put32(at, (uint32_t)value);
    put32(at + 4, (uint32_t)(value >> 32));
}

static GhosttyResult restore_history(GhosttySnapshotDecoder decoder, size_t size) {
    bool history = false;
    for (;;) {
        size_t consumed = 0;
        GhosttyResult result =
            ghostty_snapshot_decoder_get(decoder, GHOSTTY_SNAPSHOT_DECODER_DATA_SOURCE_OFFSET, &consumed);
        if (result != GHOSTTY_SUCCESS || (!history && consumed == size)) {
            return result;
        }
        result = ghostty_snapshot_decoder_next(decoder);
        if (result == GHOSTTY_NO_VALUE) {
            result = ghostty_snapshot_decoder_get(decoder, GHOSTTY_SNAPSHOT_DECODER_DATA_SOURCE_OFFSET, &consumed);
            if (result != GHOSTTY_SUCCESS) {
                return result;
            }
            return consumed == size ? GHOSTTY_SUCCESS : GHOSTTY_INVALID_VALUE;
        }
        if (result != GHOSTTY_SUCCESS) {
            return result;
        }
        GhosttySnapshotDecoderProgressKind kind;
        result = ghostty_snapshot_decoder_get(decoder, GHOSTTY_SNAPSHOT_DECODER_DATA_PROGRESS_KIND, &kind);
        if (result != GHOSTTY_SUCCESS) {
            return result;
        }
        history = history || kind == GHOSTTY_SNAPSHOT_DECODER_PROGRESS_KIND_PAGE;
    }
}

static GhosttyResult paint(GhosttyTerminal terminal, bool light) {
    const Look *look = look_of(light);
    GhosttyResult result = ghostty_terminal_set(terminal, GHOSTTY_TERMINAL_OPT_COLOR_FOREGROUND, &look->foreground);
    THEN(ghostty_terminal_set(terminal, GHOSTTY_TERMINAL_OPT_COLOR_BACKGROUND, &look->background));
    THEN(ghostty_terminal_set(terminal, GHOSTTY_TERMINAL_OPT_COLOR_CURSOR, &look->cursor));
    GhosttyColorRgb palette[256];
    THEN(ghostty_terminal_get(terminal, GHOSTTY_TERMINAL_DATA_COLOR_PALETTE_DEFAULT, palette));
    if (result == GHOSTTY_SUCCESS) {
        memcpy(palette, look->ansi, sizeof(look->ansi));
        result = ghostty_terminal_set(terminal, GHOSTTY_TERMINAL_OPT_COLOR_PALETTE, palette);
    }
    return result;
}

static GhosttyResult configure(GhosttyTerminal terminal, bool console, Kernel *kernel) {
    const uint64_t image_limit = KODOSI_TERMINAL_IMAGE_STORAGE_MAX_BYTES;
    const bool glyphs = false;
    const bool pull_scrollback = !console;
    const bool blink = false;
    const GhosttyCursorStyle cursor = GHOSTTY_CURSOR_STYLE_BLOCK;
    const size_t scrollback_lines = SCROLLBACK_LINES;
    const size_t scrollback_bytes = SCROLLBACK_BYTES;
    GhosttyResult result = ghostty_terminal_set(terminal, GHOSTTY_TERMINAL_OPT_USERDATA, kernel);
    THEN(ghostty_terminal_set(terminal, GHOSTTY_TERMINAL_OPT_CLIPBOARD_WRITE, (const void *)clipboard_write));
    THEN(ghostty_terminal_set(terminal, GHOSTTY_TERMINAL_OPT_CLIPBOARD_READ, (const void *)clipboard_read));
    THEN(ghostty_terminal_set(terminal, GHOSTTY_TERMINAL_OPT_RENDER_HOLD, (const void *)render_hold));
    THEN(ghostty_terminal_set(terminal, GHOSTTY_TERMINAL_OPT_KITTY_IMAGE_STORAGE_LIMIT, &image_limit));
    THEN(ghostty_terminal_set(terminal, GHOSTTY_TERMINAL_OPT_GLYPH_PROTOCOL, &glyphs));
    THEN(ghostty_terminal_set(terminal, GHOSTTY_TERMINAL_OPT_RESIZE_PULL_SCROLLBACK, &pull_scrollback));
    THEN(ghostty_terminal_set(terminal, GHOSTTY_TERMINAL_OPT_DEFAULT_CURSOR_STYLE, &cursor));
    THEN(ghostty_terminal_set(terminal, GHOSTTY_TERMINAL_OPT_DEFAULT_CURSOR_BLINK, &blink));
    THEN(ghostty_terminal_set(terminal, GHOSTTY_TERMINAL_OPT_SCROLLBACK_MAX_BYTES, &scrollback_bytes));
    THEN(ghostty_terminal_set(terminal, GHOSTTY_TERMINAL_OPT_SCROLLBACK_MAX_LINES, &scrollback_lines));
    THEN(paint(terminal, kernel->light));
    return result;
}

// Only the colors that a person chose outlive the terminal.
static void release(Kernel *kernel) {
    ghostty_key_encoder_free(kernel->keys);
    ghostty_mouse_encoder_free(kernel->mouse);
    ghostty_render_state_free(kernel->render);
    ghostty_terminal_free(kernel->terminal);
    free(kernel->clipboard);
    *kernel = (Kernel){.light = kernel->light};
}

// What a direct buffer holds. Empty for any other buffer.
static size_t direct(JNIEnv *env, jobject buffer, uint8_t **bytes) {
    *bytes = (*env)->GetDirectBufferAddress(env, buffer);
    const jlong length = (*env)->GetDirectBufferCapacity(env, buffer);
    return *bytes == NULL || length < 0 ? 0 : (size_t)length;
}

static jbyteArray byte_array(JNIEnv *env, const uint8_t *bytes, size_t length) {
    if (length > KODOSI_MAX_FRAME_BYTES) return NULL;
    jbyteArray array = (*env)->NewByteArray(env, (jsize)length);
    if (array != NULL && length > 0) {
        (*env)->SetByteArrayRegion(env, array, 0, (jsize)length, (const jbyte *)bytes);
    }
    return array;
}

NATIVE(jint, Install, jlong handle, jobject buffer, jlong next_sequence, jint rows, jint cols, jboolean console) {
    Kernel *kernel = kernel_of(handle);
    uint8_t *snapshot = NULL;
    const size_t size = direct(env, buffer, &snapshot);
    if (size == 0 || size > KODOSI_TERMINAL_SNAPSHOT_MAX_BYTES || rows <= 0 || cols <= 0 ||
        (uint64_t)rows * (uint64_t)cols > MAX_VISIBLE_CELLS) {
        return KERNEL_REJECTED;
    }
    GhosttySnapshotDecoder decoder = NULL;
    GhosttyTerminal terminal = NULL;
    GhosttyRenderState render = NULL;
    GhosttyKeyEncoder keys = NULL;
    GhosttyMouseEncoder mouse = NULL;
    const bool compress = true;
    const bool track_last_cell = true;
    const uint64_t image_limit = KODOSI_TERMINAL_IMAGE_STORAGE_MAX_BYTES;
    GhosttyResult result = ghostty_snapshot_decoder_new_buf(NULL, &decoder, snapshot, size);
    THEN(ghostty_snapshot_decoder_set(decoder, GHOSTTY_SNAPSHOT_DECODER_OPT_COMPRESS_HISTORY, &compress));
    THEN(ghostty_snapshot_decoder_set(decoder, GHOSTTY_SNAPSHOT_DECODER_OPT_KITTY_IMAGE_STORAGE_LIMIT, &image_limit));
    THEN(ghostty_snapshot_decoder_ready(decoder, &terminal));
    THEN(restore_history(decoder, size));
    THEN(configure(terminal, console, kernel));
    THEN(ghostty_render_state_new(NULL, &render));
    THEN(ghostty_render_state_update(render, terminal));
    uint16_t state_cols = 0;
    uint16_t state_rows = 0;
    THEN(ghostty_render_state_get(render, GHOSTTY_RENDER_STATE_DATA_COLS, &state_cols));
    THEN(ghostty_render_state_get(render, GHOSTTY_RENDER_STATE_DATA_ROWS, &state_rows));
    if (result == GHOSTTY_SUCCESS && (state_cols != cols || state_rows != rows)) {
        result = GHOSTTY_INVALID_VALUE;
    }
    THEN(ghostty_key_encoder_new(NULL, &keys));
    THEN(ghostty_mouse_encoder_new(NULL, &mouse));
    THEN(ghostty_mouse_encoder_set(mouse, GHOSTTY_MOUSE_ENCODER_OPT_TRACK_LAST_CELL, &track_last_cell));
    ghostty_snapshot_decoder_free(decoder);
    if (result != GHOSTTY_SUCCESS) {
        ghostty_key_encoder_free(keys);
        ghostty_mouse_encoder_free(mouse);
        ghostty_render_state_free(render);
        ghostty_terminal_free(terminal);
        return KERNEL_REJECTED;
    }
    release(kernel);
    kernel->terminal = terminal;
    kernel->render = render;
    kernel->keys = keys;
    kernel->mouse = mouse;
    kernel->next_sequence = (uint64_t)next_sequence;
    kernel->admitted = true;
    return KERNEL_OK;
}

NATIVE(jint, Write, jlong handle, jobject buffer, jlong sequence) {
    Kernel *kernel = kernel_of(handle);
    uint8_t *bytes = NULL;
    const size_t length = direct(env, buffer, &bytes);
    if (bytes == NULL) return KERNEL_REJECTED;
    if (!kernel->admitted) return KERNEL_NOT_READY;
    if ((uint64_t)sequence != kernel->next_sequence) return KERNEL_OUT_OF_ORDER;
    ghostty_terminal_vt_write(kernel->terminal, bytes, length);
    bool failed = false;
    if (ghostty_terminal_get(kernel->terminal, GHOSTTY_TERMINAL_DATA_VT_PROCESSING_ERROR, &failed) != GHOSTTY_SUCCESS ||
        failed) {
        release(kernel);
        return KERNEL_REJECTED;
    }
    kernel->next_sequence++;
    return KERNEL_OK;
}

typedef struct {
    uint8_t *start;
    size_t capacity;
    size_t used;
} Output;

static uint8_t *reserve(Output *output, size_t bytes) {
    size_t at = output->used;
    output->used += bytes;
    return output->used <= output->capacity ? output->start + at : NULL;
}

static void put8(Output *output, uint8_t value) {
    uint8_t *at = reserve(output, 1);
    if (at != NULL) *at = value;
}

static GhosttyResult grapheme(GhosttyRenderStateRowCells cells, Output *output, uint8_t *length) {
    uint8_t text[MAX_GRAPHEME_BYTES + 4];
    GhosttyBuffer buffer = {.ptr = NULL, .cap = 0, .len = 0};
    GhosttyResult result =
        ghostty_render_state_row_cells_get(cells, GHOSTTY_RENDER_STATE_ROW_CELLS_DATA_GRAPHEMES_UTF8, &buffer);
    if (result == GHOSTTY_SUCCESS && buffer.len == 0) {
        *length = 0;
        return GHOSTTY_SUCCESS;
    }
    if (result != GHOSTTY_OUT_OF_SPACE) {
        return result;
    }
    size_t needed = buffer.len;
    uint8_t *heap = needed > sizeof(text) ? malloc(needed) : NULL;
    buffer.ptr = heap != NULL ? heap : text;
    buffer.cap = heap != NULL ? needed : sizeof(text);
    buffer.len = 0;
    if (needed > buffer.cap) {
        return GHOSTTY_OUT_OF_MEMORY;
    }
    result = ghostty_render_state_row_cells_get(cells, GHOSTTY_RENDER_STATE_ROW_CELLS_DATA_GRAPHEMES_UTF8, &buffer);
    size_t kept = buffer.len;
    if (kept > MAX_GRAPHEME_BYTES) {
        kept = MAX_GRAPHEME_BYTES;
        while (kept > 0 && (buffer.ptr[kept] & 0xC0) == 0x80) {
            kept--;
        }
    }
    uint8_t *at = result == GHOSTTY_SUCCESS ? reserve(output, kept) : NULL;
    if (at != NULL) {
        memcpy(at, buffer.ptr, kept);
    }
    free(heap);
    *length = (uint8_t)kept;
    return result;
}

// The bytes that were written, or below zero why there is no frame: a result, or the bytes that it needs.
NATIVE(jint, Frame, jlong handle, jobject buffer, jboolean whole) {
    Kernel *kernel = kernel_of(handle);
    Output frame = {0};
    Output *output = &frame;
    output->capacity = direct(env, buffer, &output->start);
    if (output->start == NULL) return -KERNEL_REJECTED;
    if (!kernel->admitted) return -KERNEL_NOT_READY;
    GhosttyRenderState render = kernel->render;
    const Look *look = look_of(kernel->light);
    GhosttyResult result = ghostty_render_state_update(render, kernel->terminal);
    uint16_t cols = 0;
    uint16_t rows = 0;
    GhosttyRenderStateColors colors = GHOSTTY_INIT_SIZED(GhosttyRenderStateColors);
    GhosttyRenderStateCursor cursor = GHOSTTY_INIT_SIZED(GhosttyRenderStateCursor);
    GhosttyRenderStateDirty dirty = GHOSTTY_RENDER_STATE_DIRTY_FULL;
    uint64_t placements = 0;
    bool mouse_tracking = false;
    THEN(ghostty_render_state_get(render, GHOSTTY_RENDER_STATE_DATA_COLS, &cols));
    THEN(ghostty_render_state_get(render, GHOSTTY_RENDER_STATE_DATA_ROWS, &rows));
    THEN(ghostty_render_state_get(render, GHOSTTY_RENDER_STATE_DATA_COLORS, &colors));
    THEN(ghostty_render_state_get(render, GHOSTTY_RENDER_STATE_DATA_CURSOR, &cursor));
    THEN(ghostty_render_state_get(render, GHOSTTY_RENDER_STATE_DATA_DIRTY, &dirty));
    THEN(ghostty_render_state_get(render, GHOSTTY_RENDER_STATE_DATA_IMAGE_PLACEMENTS_GENERATION, &placements));
    THEN(ghostty_terminal_get(kernel->terminal, GHOSTTY_TERMINAL_DATA_MOUSE_TRACKING, &mouse_tracking));
    if (result != GHOSTTY_SUCCESS || (uint64_t)cols * rows > MAX_VISIBLE_CELLS) {
        return -KERNEL_REJECTED;
    }
    const bool every = whole || dirty == GHOSTTY_RENDER_STATE_DIRTY_FULL;
    uint8_t *header = reserve(output, FRAME_HEADER_BYTES);
    if (header != NULL) {
        bool visible = cursor.visible && cursor.viewport_has_value;
        put16(header, cols);
        put16(header + 2, rows);
        put16(header + 4, cursor.viewport_has_value ? cursor.viewport_x : 0);
        put16(header + 6, cursor.viewport_has_value ? cursor.viewport_y : 0);
        header[8] = visible;
        header[9] = (uint8_t)cursor.visual_style;
        header[10] = mouse_tracking;
        header[11] = cursor.viewport_has_value && cursor.wide_tail;
        put32(header + 12, rgb(colors.background));
        put32(header + 16, rgb(colors.cursor_has_value ? colors.cursor : colors.foreground));
        put64(header + 20, placements);
    }

    GhosttyRenderStateRowIterator row_iterator = NULL;
    GhosttyRenderStateRowCells cells = NULL;
    result = ghostty_render_state_row_iterator_new(NULL, &row_iterator);
    THEN(ghostty_render_state_get(render, GHOSTTY_RENDER_STATE_DATA_ROW_ITERATOR, &row_iterator));
    THEN(ghostty_render_state_row_cells_new(NULL, &cells));
    uint16_t row = 0;
    while (result == GHOSTTY_SUCCESS && ghostty_render_state_row_iterator_next(row_iterator)) {
        if (row >= rows) {
            result = GHOSTTY_INVALID_VALUE;
            break;
        }
        bool changed = every;
        if (!changed) {
            result = ghostty_render_state_row_get(row_iterator, GHOSTTY_RENDER_STATE_ROW_DATA_DIRTY, &changed);
            if (result != GHOSTTY_SUCCESS) {
                break;
            }
        }
        if (!changed) {
            put8(output, 0);
            row++;
            continue;
        }
        GhosttyRenderStateRowSelection selection = GHOSTTY_INIT_SIZED(GhosttyRenderStateRowSelection);
        GhosttyResult selected =
            ghostty_render_state_row_get(row_iterator, GHOSTTY_RENDER_STATE_ROW_DATA_SELECTION, &selection);
        GhosttyRow raw_row = 0;
        bool wrapped = false;
        bool continuation = false;
        result = ghostty_render_state_row_get(row_iterator, GHOSTTY_RENDER_STATE_ROW_DATA_RAW, &raw_row);
        THEN(ghostty_row_get(raw_row, GHOSTTY_ROW_DATA_WRAP, &wrapped));
        THEN(ghostty_row_get(raw_row, GHOSTTY_ROW_DATA_WRAP_CONTINUATION, &continuation));
        put8(output, ROW_CHANGED | (wrapped ? ROW_WRAPS : 0) | (continuation ? ROW_CONTINUES : 0));
        THEN(ghostty_render_state_row_get(row_iterator, GHOSTTY_RENDER_STATE_ROW_DATA_CELLS, &cells));
        uint16_t column = 0;
        while (result == GHOSTTY_SUCCESS && ghostty_render_state_row_cells_next(cells)) {
            if (column >= cols) {
                result = GHOSTTY_INVALID_VALUE;
                break;
            }
            GhosttyStyle style = {0};
            GhosttyColorRgb foreground = colors.foreground;
            GhosttyColorRgb background = colors.background;
            GhosttyCell raw = 0;
            GhosttyCellWide wide = GHOSTTY_CELL_WIDE_NARROW;
            result = ghostty_render_state_row_cells_get(cells, GHOSTTY_RENDER_STATE_ROW_CELLS_DATA_STYLE, &style);
            bool has_foreground =
                ghostty_render_state_row_cells_get(cells, GHOSTTY_RENDER_STATE_ROW_CELLS_DATA_FG_COLOR, &foreground) ==
                GHOSTTY_SUCCESS;
            bool has_background =
                ghostty_render_state_row_cells_get(cells, GHOSTTY_RENDER_STATE_ROW_CELLS_DATA_BG_COLOR, &background) ==
                GHOSTTY_SUCCESS;
            THEN(ghostty_render_state_row_cells_get(cells, GHOSTTY_RENDER_STATE_ROW_CELLS_DATA_RAW, &raw));
            THEN(ghostty_cell_get(raw, GHOSTTY_CELL_DATA_WIDE, &wide));
            uint8_t *cell = reserve(output, CELL_BYTES);
            uint8_t text_length = 0;
            if (result == GHOSTTY_SUCCESS && !(style.flags & GHOSTTY_STYLE_FLAG_INVISIBLE)) {
                result = grapheme(cells, output, &text_length);
            }
            if (result != GHOSTTY_SUCCESS) {
                break;
            }
            uint16_t index = column++;
            if (cell == NULL) {
                continue;
            }
            if (!has_foreground) {
                foreground = colors.foreground;
            }
            uint32_t fg = rgb(foreground);
            uint32_t bg = has_background ? rgb(background) : 0;
            bool reversed = style.flags & GHOSTTY_STYLE_FLAG_INVERSE;
            if (reversed) {
                uint32_t swapped = has_background ? bg : rgb(colors.background);
                bg = fg;
                fg = swapped;
            }
            if (style.flags & GHOSTTY_STYLE_FLAG_FAINT) {
                fg = (fg & 0x00FFFFFFu) | 0xA0000000u;
            }
            if (selected == GHOSTTY_SUCCESS && index >= selection.start_x && index <= selection.end_x) {
                reversed = true;
                bg = look->selection_background;
                if (look->selection_foreground != 0) {
                    fg = look->selection_foreground;
                }
            }
            uint32_t codepoint = 0;
            if (text_length != 0 && ghostty_cell_get(raw, GHOSTTY_CELL_DATA_CODEPOINT, &codepoint) == GHOSTTY_SUCCESS &&
                !graphic(codepoint)) {
                fg = contrasted(kernel, look->minimum_contrast, fg, bg != 0 ? bg : rgb(colors.background));
            }
            uint16_t flags = (style.flags & GHOSTTY_STYLE_FLAG_BOLD ? CELL_BOLD : 0) |
                             (style.flags & GHOSTTY_STYLE_FLAG_ITALIC ? CELL_ITALIC : 0) |
                             (GHOSTTY_STYLE_UNDERLINE(style) != 0 ? CELL_UNDERLINE : 0) |
                             (style.flags & GHOSTTY_STYLE_FLAG_STRIKETHROUGH ? CELL_STRIKETHROUGH : 0) |
                             (style.flags & GHOSTTY_STYLE_FLAG_OVERLINE ? CELL_OVERLINE : 0) |
                             (reversed ? CELL_REVERSED : 0);
            put32(cell, fg);
            put32(cell + 4, bg);
            put16(cell + 8, flags);
            cell[10] = wide == GHOSTTY_CELL_WIDE_WIDE ? 2 : (wide == GHOSTTY_CELL_WIDE_NARROW ? 1 : 0);
            cell[11] = text_length;
        }
        if (result == GHOSTTY_SUCCESS && column != cols) {
            result = GHOSTTY_INVALID_VALUE;
        }
        row++;
    }
    ghostty_render_state_row_cells_free(cells);
    ghostty_render_state_row_iterator_free(row_iterator);
    if (result == GHOSTTY_SUCCESS && row != rows) {
        result = GHOSTTY_INVALID_VALUE;
    }
    if (result != GHOSTTY_SUCCESS) {
        return -KERNEL_REJECTED;
    }
    if (output->used > output->capacity) {
        return -(jint)output->used;
    }
    ghostty_render_state_clean(render);
    return (jint)output->used;
}

static GhosttyKey ghostty_key(jint key, const char *text) {
    switch (key) {
    case KEY_ENTER: return GHOSTTY_KEY_ENTER;
    case KEY_BACKSPACE: return GHOSTTY_KEY_BACKSPACE;
    case KEY_TAB: return GHOSTTY_KEY_TAB;
    case KEY_ESCAPE: return GHOSTTY_KEY_ESCAPE;
    case KEY_UP: return GHOSTTY_KEY_ARROW_UP;
    case KEY_DOWN: return GHOSTTY_KEY_ARROW_DOWN;
    case KEY_LEFT: return GHOSTTY_KEY_ARROW_LEFT;
    case KEY_RIGHT: return GHOSTTY_KEY_ARROW_RIGHT;
    case KEY_HOME: return GHOSTTY_KEY_HOME;
    case KEY_END: return GHOSTTY_KEY_END;
    case KEY_PAGE_UP: return GHOSTTY_KEY_PAGE_UP;
    case KEY_PAGE_DOWN: return GHOSTTY_KEY_PAGE_DOWN;
    case KEY_DELETE: return GHOSTTY_KEY_DELETE;
    default: break;
    }
    char lower = text != NULL && text[0] != '\0' && text[1] == '\0' ? (char)tolower((unsigned char)text[0]) : '\0';
    if (lower >= 'a' && lower <= 'z') {
        return (GhosttyKey)(GHOSTTY_KEY_A + (lower - 'a'));
    }
    if (lower >= '0' && lower <= '9') {
        return (GhosttyKey)(GHOSTTY_KEY_DIGIT_0 + (lower - '0'));
    }
    return GHOSTTY_KEY_UNIDENTIFIED;
}

static GhosttyMods mods_of(jint modifiers) {
    return (modifiers & MOD_SHIFT ? GHOSTTY_MODS_SHIFT : 0) | (modifiers & MOD_CONTROL ? GHOSTTY_MODS_CTRL : 0) |
           (modifiers & MOD_ALT ? GHOSTTY_MODS_ALT : 0);
}

NATIVE(jbyteArray, EncodeKey, jlong handle, jint key, jint modifiers, jstring text) {
    Kernel *kernel = kernel_of(handle);
    GhosttyKeyEvent event = NULL;
    if (!kernel->admitted || ghostty_key_event_new(NULL, &event) != GHOSTTY_SUCCESS) return NULL;
    const char *utf8 = text != NULL ? (*env)->GetStringUTFChars(env, text, NULL) : NULL;
    ghostty_key_encoder_set_from_terminal(kernel->keys, kernel->terminal);
    ghostty_key_event_set_action(event, GHOSTTY_KEY_ACTION_PRESS);
    ghostty_key_event_set_key(event, ghostty_key(key, utf8));
    ghostty_key_event_set_mods(event, mods_of(modifiers));
    if (utf8 != NULL && utf8[0] != '\0') {
        ghostty_key_event_set_utf8(event, (GhosttyString){.ptr = (const uint8_t *)utf8, .len = strlen(utf8)});
        if ((unsigned char)utf8[0] < 0x80) {
            ghostty_key_event_set_unshifted_codepoint(event, (uint32_t)tolower((unsigned char)utf8[0]));
        }
    }
    uint8_t encoded[128];
    size_t length = 0;
    GhosttyResult result = ghostty_key_encoder_encode(kernel->keys, event, encoded, sizeof(encoded), &length);
    ghostty_key_event_free(event);
    if (utf8 != NULL) (*env)->ReleaseStringUTFChars(env, text, utf8);
    return result == GHOSTTY_SUCCESS && length <= sizeof(encoded) ? byte_array(env, encoded, length) : NULL;
}

NATIVE(jbyteArray, EncodePaste, jlong handle, jbyteArray text) {
    Kernel *kernel = kernel_of(handle);
    const size_t length = (size_t)(*env)->GetArrayLength(env, text);
    GhosttyTerminalModeConfig bracketed = {.mode = GHOSTTY_MODE_BRACKETED_PASTE, .value = false};
    if (!kernel->admitted || length == 0 ||
        ghostty_terminal_get(kernel->terminal, GHOSTTY_TERMINAL_DATA_MODE, &bracketed) != GHOSTTY_SUCCESS) {
        return NULL;
    }
    char *copy = malloc(length);
    if (copy == NULL) return NULL;
    (*env)->GetByteArrayRegion(env, text, 0, (jsize)length, (jbyte *)copy);
    uint8_t *encoded = NULL;
    size_t size = 0;
    jbyteArray result = NULL;
    if (ghostty_paste_encode(copy, length, bracketed.value, NULL, 0, &size) == GHOSTTY_OUT_OF_SPACE &&
        size <= KODOSI_MAX_FRAME_BYTES && (encoded = malloc(size)) != NULL &&
        ghostty_paste_encode(copy, length, bracketed.value, encoded, size, &size) == GHOSTTY_SUCCESS) {
        result = byte_array(env, encoded, size);
    }
    free(encoded);
    free(copy);
    return result;
}

NATIVE(jlong, Create) {
    pthread_mutex_lock(&platform_lock);
    if (kernel_class == NULL) {
        (*env)->GetJavaVM(env, &java_vm);
        kernel_class = (*env)->NewGlobalRef(env, type);
        decode_png_method = (*env)->GetStaticMethodID(env, type, "decodePng", "([B)Landroid/graphics/Bitmap;");
        ghostty_sys_set(GHOSTTY_SYS_OPT_DECODE_PNG, (const void *)decode_png);
    }
    pthread_mutex_unlock(&platform_lock);
    if (kernel_class == NULL || decode_png_method == NULL) return 0;
    return (jlong)(intptr_t)calloc(1, sizeof(Kernel));
}

NATIVE(void, Destroy, jlong handle) {
    Kernel *kernel = kernel_of(handle);
    release(kernel);
    free(kernel);
}

NATIVE(jint, Resize, jlong handle, jlong at_sequence, jint rows, jint cols, jint cell_width, jint cell_height) {
    Kernel *kernel = kernel_of(handle);
    if (rows <= 0 || cols <= 0 || rows > UINT16_MAX || cols > UINT16_MAX || cell_width < 0 || cell_height < 0) {
        return KERNEL_REJECTED;
    }
    if (!kernel->admitted) return KERNEL_NOT_READY;
    if ((uint64_t)at_sequence != kernel->next_sequence) return KERNEL_OUT_OF_ORDER;
    return ghostty_terminal_resize(kernel->terminal, (uint16_t)cols, (uint16_t)rows, (uint32_t)cell_width,
                                   (uint32_t)cell_height) == GHOSTTY_SUCCESS
               ? KERNEL_OK
               : KERNEL_REJECTED;
}

NATIVE(void, Look, jlong handle, jboolean light) {
    Kernel *kernel = kernel_of(handle);
    kernel->light = light;
    memset(kernel->contrast, 0, sizeof(kernel->contrast));
    if (kernel->admitted) paint(kernel->terminal, light);
}

// True when the screen moved.
NATIVE(jboolean, Scroll, jlong handle, jint rows) {
    Kernel *kernel = kernel_of(handle);
    if (!kernel->admitted) return false;
    GhosttyTerminalScrollbar before = {0};
    GhosttyTerminalScrollbar after = {0};
    GhosttyTerminalScrollViewport move = {0};
    move.tag = rows == 0 ? GHOSTTY_TERMINAL_SCROLL_VIEWPORT_BOTTOM : GHOSTTY_TERMINAL_SCROLL_VIEWPORT_DELTA;
    move.value.delta = rows;
    ghostty_terminal_get(kernel->terminal, GHOSTTY_TERMINAL_DATA_SCROLLBAR, &before);
    ghostty_terminal_scroll_viewport(kernel->terminal, move);
    ghostty_terminal_get(kernel->terminal, GHOSTTY_TERMINAL_DATA_SCROLLBAR, &after);
    return before.offset != after.offset;
}

static GhosttyResult viewport_ref(Kernel *kernel, jint column, jint row, GhosttyGridRef *ref) {
    if (!kernel->admitted || column < 0 || column > UINT16_MAX || row < 0) {
        return GHOSTTY_INVALID_VALUE;
    }
    GhosttyPoint point = {.tag = GHOSTTY_POINT_TAG_VIEWPORT};
    point.value.coordinate.x = (uint16_t)column;
    point.value.coordinate.y = (uint32_t)row;
    return ghostty_terminal_grid_ref(kernel->terminal, point, ref);
}

NATIVE(jbyteArray, Link, jlong handle, jint column, jint row) {
    Kernel *kernel = kernel_of(handle);
    GhosttyGridRef ref = {0};
    jbyteArray result = NULL;
    size_t length = 0;
    if (viewport_ref(kernel, column, row, &ref) == GHOSTTY_SUCCESS &&
        ghostty_grid_ref_hyperlink_uri(&ref, NULL, 0, &length) == GHOSTTY_OUT_OF_SPACE &&
        length > 0 && length <= KODOSI_MAX_FRAME_BYTES) {
        uint8_t *bytes = malloc(length);
        if (bytes != NULL && ghostty_grid_ref_hyperlink_uri(&ref, bytes, length, &length) == GHOSTTY_SUCCESS) {
            result = byte_array(env, bytes, length);
        }
        free(bytes);
    }
    return result;
}

static bool precedes(Kernel *kernel, GhosttyGridRef cell, GhosttyGridRef other) {
    const GhosttySelection span = {.start = other, .end = cell};
    GhosttySelectionOrder order = GHOSTTY_SELECTION_ORDER_FORWARD;
    return ghostty_terminal_selection_order(kernel->terminal, &span, &order) == GHOSTTY_SUCCESS &&
           order == GHOSTTY_SELECTION_ORDER_REVERSE;
}

// The word that began the selection stays whole. The selection starts at its first cell, or at its last one
// when the finger is before the word, so the same word is found again.
static void extend_selection(Kernel *kernel, GhosttyGridRef to, GhosttySelection *selection) {
    if (ghostty_terminal_get(kernel->terminal, GHOSTTY_TERMINAL_DATA_SELECTION, selection) != GHOSTTY_SUCCESS) {
        selection->start = to;
    }
    GhosttySelection word = {0};
    GhosttyTerminalSelectWordOptions options = {.size = sizeof(options), .ref = selection->start};
    if (ghostty_terminal_select_word(kernel->terminal, &options, &word) != GHOSTTY_SUCCESS) {
        word = (GhosttySelection){.start = selection->start, .end = selection->start};
    }
    if (precedes(kernel, to, word.start)) {
        *selection = (GhosttySelection){.start = word.end, .end = to};
    } else if (precedes(kernel, word.end, to)) {
        *selection = (GhosttySelection){.start = word.start, .end = to};
    } else {
        *selection = word;
    }
}

NATIVE(void, Select, jlong handle, jint column, jint row, jboolean word) {
    Kernel *kernel = kernel_of(handle);
    if (kernel->admitted) {
        GhosttySelection selection = {0};
        GhosttyResult result = GHOSTTY_NO_VALUE;
        if (column == -2) {
            ghostty_terminal_set(kernel->terminal, GHOSTTY_TERMINAL_OPT_SELECTION, NULL);
        } else if (column == -1) {
            result = ghostty_terminal_select_all(kernel->terminal, &selection);
        } else {
            GhosttyGridRef ref = {0};
            if (viewport_ref(kernel, column, row, &ref) == GHOSTTY_SUCCESS) {
                if (word) {
                    GhosttyTerminalSelectWordOptions options = {.size = sizeof(options), .ref = ref};
                    result = ghostty_terminal_select_word(kernel->terminal, &options, &selection);
                } else {
                    extend_selection(kernel, ref, &selection);
                    result = GHOSTTY_SUCCESS;
                }
            }
        }
        if (result == GHOSTTY_SUCCESS) {
            ghostty_terminal_set(kernel->terminal, GHOSTTY_TERMINAL_OPT_SELECTION, &selection);
        }
    }
}

NATIVE(jbyteArray, Selected, jlong handle) {
    Kernel *kernel = kernel_of(handle);
    GhosttySelection selection = {0};
    GhosttyFormatter formatter = NULL;
    const bool unwrap = true;
    size_t length = 0;
    jbyteArray result = NULL;
    if (kernel->admitted &&
        ghostty_terminal_get(kernel->terminal, GHOSTTY_TERMINAL_DATA_SELECTION, &selection) == GHOSTTY_SUCCESS &&
        ghostty_formatter_terminal_new(NULL, &formatter, kernel->terminal) == GHOSTTY_SUCCESS &&
        ghostty_formatter_set(formatter, GHOSTTY_FORMATTER_OPT_UNWRAP, &unwrap) == GHOSTTY_SUCCESS &&
        ghostty_formatter_set(formatter, GHOSTTY_FORMATTER_OPT_SELECTION, &selection) == GHOSTTY_SUCCESS &&
        ghostty_formatter_format_buf(formatter, NULL, 0, &length) == GHOSTTY_OUT_OF_SPACE &&
        length <= KODOSI_MAX_FRAME_BYTES) {
        uint8_t *bytes = malloc(length);
        if (bytes != NULL && ghostty_formatter_format_buf(formatter, bytes, length, &length) == GHOSTTY_SUCCESS) {
            result = byte_array(env, bytes, length);
        }
        free(bytes);
    }
    ghostty_formatter_free(formatter);
    return result;
}

NATIVE(jbyteArray, Mouse, jlong handle, jint action, jfloat x, jfloat y, jint width, jint height, jint cell_width,
       jint cell_height, jint button, jint modifiers) {
    if (action < 0 || action > 2 || width <= 0 || height <= 0 || cell_width <= 0 || cell_height <= 0 ||
        button < 0 || button > 11) {
        return NULL;
    }
    Kernel *kernel = kernel_of(handle);
    GhosttyMouseEvent event = NULL;
    jbyteArray result = NULL;
    if (kernel->admitted && ghostty_mouse_event_new(NULL, &event) == GHOSTTY_SUCCESS) {
        GhosttyMouseEncoder encoder = kernel->mouse;
        ghostty_mouse_encoder_set_from_terminal(encoder, kernel->terminal);
        GhosttyMouseEncoderSize size = {.size = sizeof(size), .screen_width = (uint32_t)width,
            .screen_height = (uint32_t)height, .cell_width = (uint32_t)cell_width, .cell_height = (uint32_t)cell_height};
        const bool pressed = action != GHOSTTY_MOUSE_ACTION_RELEASE && button != 0;
        ghostty_mouse_encoder_set(encoder, GHOSTTY_MOUSE_ENCODER_OPT_SIZE, &size);
        ghostty_mouse_encoder_set(encoder, GHOSTTY_MOUSE_ENCODER_OPT_ANY_BUTTON_PRESSED, &pressed);
        ghostty_mouse_event_set_action(event, (GhosttyMouseAction)action);
        if (button != 0) {
            ghostty_mouse_event_set_button(event, (GhosttyMouseButton)button);
        }
        ghostty_mouse_event_set_position(event, (GhosttyMousePosition){.x = x, .y = y});
        ghostty_mouse_event_set_mods(event, mods_of(modifiers));
        uint8_t bytes[128];
        size_t length = 0;
        if (ghostty_mouse_encoder_encode(encoder, event, bytes, sizeof(bytes), &length) == GHOSTTY_SUCCESS) {
            result = byte_array(env, bytes, length);
        }
    }
    ghostty_mouse_event_free(event);
    return result;
}

NATIVE(jbyteArray, Clipboard, jlong handle) {
    Kernel *kernel = kernel_of(handle);
    jbyteArray result = NULL;
    if (kernel->clipboard_kind != 0 || kernel->clipboard_read) {
        result = (*env)->NewByteArray(env, (jsize)kernel->clipboard_len + 1);
        if (result != NULL) {
            jbyte flags = (jbyte)(kernel->clipboard_kind | (kernel->clipboard_read ? 8 : 0));
            (*env)->SetByteArrayRegion(env, result, 0, 1, &flags);
            if (kernel->clipboard_len != 0) {
                (*env)->SetByteArrayRegion(env, result, 1, (jsize)kernel->clipboard_len, (const jbyte *)kernel->clipboard);
            }
        }
        free(kernel->clipboard);
        kernel->clipboard = NULL;
        kernel->clipboard_len = 0;
        kernel->clipboard_kind = 0;
        kernel->clipboard_read = false;
    }
    return result;
}

NATIVE(jlong, HeldFor, jlong handle) {
    Kernel *kernel = kernel_of(handle);
    return kernel->held_since == 0 ? -1 : (jlong)(monotonic_millis() - kernel->held_since);
}

NATIVE(jlong, Tick, jlong handle, jlong now) {
    Kernel *kernel = kernel_of(handle);
    GhosttyKittyGraphics graphics = NULL;
    uint64_t next = 0;
    jlong result = -1;
    if (kernel->admitted &&
        ghostty_terminal_get(kernel->terminal, GHOSTTY_TERMINAL_DATA_KITTY_GRAPHICS, &graphics) == GHOSTTY_SUCCESS &&
        ghostty_kitty_graphics_animation_tick(graphics, (uint64_t)now, &next) == GHOSTTY_SUCCESS) {
        result = next > (uint64_t)now ? (jlong)(next - (uint64_t)now) : 0;
    }
    return result;
}

NATIVE(jlongArray, Images, jlong handle) {
    Kernel *kernel = kernel_of(handle);
    GhosttyRenderStateImageIterator iterator = NULL;
    GhosttyKittyGraphics graphics = NULL;
    jlong *placements = NULL;
    size_t count = 0;
    size_t capacity = 0;
    if (kernel->admitted &&
        ghostty_terminal_get(kernel->terminal, GHOSTTY_TERMINAL_DATA_KITTY_GRAPHICS, &graphics) == GHOSTTY_SUCCESS &&
        ghostty_render_state_image_iterator_new(NULL, &iterator) == GHOSTTY_SUCCESS &&
        ghostty_render_state_get(kernel->render, GHOSTTY_RENDER_STATE_DATA_IMAGE_ITERATOR, &iterator) == GHOSTTY_SUCCESS) {
        while (ghostty_render_state_image_iterator_next(iterator) && count < MAX_VISIBLE_CELLS) {
            GhosttyImageProtocol protocol;
            GhosttyImageLayer layer;
            uint32_t id, ox, oy, width, height, sx, sy, sw, sh, iw = 0, ih = 0;
            uint64_t generation;
            int32_t column, row, z;
            const GhosttyRenderStateImageData keys[] = {
                GHOSTTY_RENDER_STATE_IMAGE_DATA_PROTOCOL, GHOSTTY_RENDER_STATE_IMAGE_DATA_IMAGE_ID,
                GHOSTTY_RENDER_STATE_IMAGE_DATA_IMAGE_GENERATION, GHOSTTY_RENDER_STATE_IMAGE_DATA_LAYER,
                GHOSTTY_RENDER_STATE_IMAGE_DATA_Z, GHOSTTY_RENDER_STATE_IMAGE_DATA_VIEWPORT_COL,
                GHOSTTY_RENDER_STATE_IMAGE_DATA_VIEWPORT_ROW, GHOSTTY_RENDER_STATE_IMAGE_DATA_CELL_OFFSET_X,
                GHOSTTY_RENDER_STATE_IMAGE_DATA_CELL_OFFSET_Y, GHOSTTY_RENDER_STATE_IMAGE_DATA_PIXEL_WIDTH,
                GHOSTTY_RENDER_STATE_IMAGE_DATA_PIXEL_HEIGHT, GHOSTTY_RENDER_STATE_IMAGE_DATA_SOURCE_X,
                GHOSTTY_RENDER_STATE_IMAGE_DATA_SOURCE_Y, GHOSTTY_RENDER_STATE_IMAGE_DATA_SOURCE_WIDTH,
                GHOSTTY_RENDER_STATE_IMAGE_DATA_SOURCE_HEIGHT,
            };
            void *values[] = {&protocol, &id, &generation, &layer, &z, &column, &row, &ox, &oy,
                &width, &height, &sx, &sy, &sw, &sh};
            if (ghostty_render_state_image_get_multi(iterator, 15, keys, values, NULL) != GHOSTTY_SUCCESS ||
                protocol != GHOSTTY_IMAGE_PROTOCOL_KITTY) continue;
            GhosttyKittyGraphicsImage image = ghostty_kitty_graphics_image(graphics, id);
            if (image == NULL ||
                ghostty_kitty_graphics_image_get(image, GHOSTTY_KITTY_GRAPHICS_IMAGE_DATA_WIDTH, &iw) != GHOSTTY_SUCCESS ||
                ghostty_kitty_graphics_image_get(image, GHOSTTY_KITTY_GRAPHICS_IMAGE_DATA_HEIGHT, &ih) != GHOSTTY_SUCCESS)
                continue;
            if (count == capacity) {
                size_t next = capacity == 0 ? 16 : capacity * 2;
                jlong *grown = realloc(placements, next * 16 * sizeof(jlong));
                if (grown == NULL) break;
                placements = grown;
                capacity = next;
            }
            const jlong part[] = {(jlong)id, (jlong)generation, (jlong)layer, z, column, row, ox, oy,
                width, height, sx, sy, sw, sh, iw, ih};
            memcpy(placements + count * 16, part, sizeof(part));
            count++;
        }
    }
    jlongArray result = (*env)->NewLongArray(env, (jsize)(count * 16));
    if (result != NULL && count != 0) {
        (*env)->SetLongArrayRegion(env, result, 0, (jsize)(count * 16), placements);
    }
    free(placements);
    ghostty_render_state_image_iterator_free(iterator);
    return result;
}

NATIVE(jobject, Image, jlong handle, jlong id, jlong expected_generation, jlong maximum_pixels) {
    Kernel *kernel = kernel_of(handle);
    GhosttyKittyGraphics graphics = NULL;
    GhosttyKittyGraphicsImage image = NULL;
    uint32_t width = 0, height = 0;
    uint64_t generation = 0;
    GhosttyString pixels = {0};
    GhosttyKittyImageFormat format;
    jobject bitmap = NULL;
    if (!kernel->admitted ||
        ghostty_terminal_get(kernel->terminal, GHOSTTY_TERMINAL_DATA_KITTY_GRAPHICS, &graphics) != GHOSTTY_SUCCESS ||
        (image = ghostty_kitty_graphics_image(graphics, (uint32_t)id)) == NULL ||
        ghostty_kitty_graphics_image_get(image, GHOSTTY_KITTY_GRAPHICS_IMAGE_DATA_GENERATION, &generation) !=
            GHOSTTY_SUCCESS ||
        generation != (uint64_t)expected_generation ||
        ghostty_kitty_graphics_image_get(image, GHOSTTY_KITTY_GRAPHICS_IMAGE_DATA_WIDTH, &width) != GHOSTTY_SUCCESS ||
        ghostty_kitty_graphics_image_get(image, GHOSTTY_KITTY_GRAPHICS_IMAGE_DATA_HEIGHT, &height) != GHOSTTY_SUCCESS ||
        ghostty_kitty_graphics_image_get(image, GHOSTTY_KITTY_GRAPHICS_IMAGE_DATA_PIXELS, &pixels) != GHOSTTY_SUCCESS ||
        ghostty_kitty_graphics_image_get(image, GHOSTTY_KITTY_GRAPHICS_IMAGE_DATA_FORMAT, &format) != GHOSTTY_SUCCESS ||
        width == 0 || height == 0 || pixels.ptr == NULL || maximum_pixels < 1 ||
        pixels.len > KODOSI_TERMINAL_IMAGE_STORAGE_MAX_BYTES) goto finish;
    unsigned bpp;
    switch (format) {
        case GHOSTTY_KITTY_IMAGE_FORMAT_RGB: bpp = 3; break;
        case GHOSTTY_KITTY_IMAGE_FORMAT_RGBA: bpp = 4; break;
        case GHOSTTY_KITTY_IMAGE_FORMAT_GRAY_ALPHA: bpp = 2; break;
        case GHOSTTY_KITTY_IMAGE_FORMAT_GRAY: bpp = 1; break;
        default: goto finish;
    }
    if ((uint64_t)width * height * bpp != pixels.len) goto finish;
    uint32_t sample = 1;
    while ((width + sample - 1) / sample > 8192 || (height + sample - 1) / sample > 8192 ||
        (uint64_t)((width + sample - 1) / sample) * ((height + sample - 1) / sample) >
            (uint64_t)maximum_pixels) sample *= 2;
    uint32_t output_width = (width + sample - 1) / sample;
    uint32_t output_height = (height + sample - 1) / sample;
    jclass bitmap_type = (*env)->FindClass(env, "android/graphics/Bitmap");
    jclass config_type = (*env)->FindClass(env, "android/graphics/Bitmap$Config");
    if (bitmap_type == NULL || config_type == NULL) goto finish;
    jfieldID config_field = (*env)->GetStaticFieldID(env, config_type, "ARGB_8888", "Landroid/graphics/Bitmap$Config;");
    jmethodID create = (*env)->GetStaticMethodID(env, bitmap_type, "createBitmap", "(IILandroid/graphics/Bitmap$Config;)Landroid/graphics/Bitmap;");
    jobject config = config_field != NULL ? (*env)->GetStaticObjectField(env, config_type, config_field) : NULL;
    if (create != NULL && config != NULL) {
        bitmap = (*env)->CallStaticObjectMethod(env, bitmap_type, create, (jint)output_width, (jint)output_height, config);
    }
    (*env)->DeleteLocalRef(env, bitmap_type);
    (*env)->DeleteLocalRef(env, config_type);
    if (config != NULL) (*env)->DeleteLocalRef(env, config);
    if ((*env)->ExceptionCheck(env) || bitmap == NULL) goto finish;
    AndroidBitmapInfo info;
    void *destination = NULL;
    if (AndroidBitmap_getInfo(env, bitmap, &info) != ANDROID_BITMAP_RESULT_SUCCESS ||
        info.format != ANDROID_BITMAP_FORMAT_RGBA_8888 ||
        AndroidBitmap_lockPixels(env, bitmap, &destination) != ANDROID_BITMAP_RESULT_SUCCESS) {
        (*env)->DeleteLocalRef(env, bitmap);
        bitmap = NULL;
        goto finish;
    }
    for (uint32_t y = 0; y < output_height; y++) {
        uint8_t *line = (uint8_t *)destination + (size_t)y * info.stride;
        for (uint32_t x = 0; x < output_width; x++) {
            const uint8_t *pixel = pixels.ptr + ((size_t)y * sample * width + (size_t)x * sample) * bpp;
            uint8_t alpha = format == GHOSTTY_KITTY_IMAGE_FORMAT_RGBA ? pixel[3] :
                (format == GHOSTTY_KITTY_IMAGE_FORMAT_GRAY_ALPHA ? pixel[1] : 255);
            const bool gray = format == GHOSTTY_KITTY_IMAGE_FORMAT_GRAY || format == GHOSTTY_KITTY_IMAGE_FORMAT_GRAY_ALPHA;
            line[x * 4] = (uint8_t)((unsigned)pixel[0] * alpha / 255);
            line[x * 4 + 1] = (uint8_t)((unsigned)pixel[gray ? 0 : 1] * alpha / 255);
            line[x * 4 + 2] = (uint8_t)((unsigned)pixel[gray ? 0 : 2] * alpha / 255);
            line[x * 4 + 3] = alpha;
        }
    }
    AndroidBitmap_unlockPixels(env, bitmap);
finish:
    if ((*env)->ExceptionCheck(env)) {
        (*env)->ExceptionClear(env);
        return NULL;
    }
    return bitmap;
}
