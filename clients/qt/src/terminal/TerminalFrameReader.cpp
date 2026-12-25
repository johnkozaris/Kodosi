#include "terminal/TerminalFrameReader.hpp"
#include "terminal/GhosttyCall.hpp"

#include <kodosi_vt.h>

#include <algorithm>
#include <array>
#include <memory>
#include <utility>

using namespace Qt::StringLiterals;

namespace kodosi {
namespace {

constexpr std::size_t maximumGraphemeBytes = 4'096;

using Failure = GhosttyTerminalKernel::Failure;
using RowIteratorHandle = GhosttyHandle<GhosttyRenderStateRowIterator, ghostty_render_state_row_iterator_free>;
using RowCellsHandle = GhosttyHandle<GhosttyRenderStateRowCells, ghostty_render_state_row_cells_free>;

static_assert(static_cast<int>(TerminalCursorStyle::Bar) == GHOSTTY_CURSOR_STYLE_BAR);
static_assert(static_cast<int>(TerminalCursorStyle::Block) == GHOSTTY_CURSOR_STYLE_BLOCK);
static_assert(static_cast<int>(TerminalCursorStyle::Underline) == GHOSTTY_CURSOR_STYLE_UNDERLINE);
static_assert(static_cast<int>(TerminalCursorStyle::HollowBlock) == GHOSTTY_CURSOR_STYLE_BLOCK_HOLLOW);

QColor color(const GhosttyColorRgb value)
{
    return {value.r, value.g, value.b};
}

std::optional<Qt::CursorShape> programPointer(const GhosttyMouseShape shape)
{
    switch (shape) {
    case GHOSTTY_MOUSE_SHAPE_TEXT:
        return std::nullopt;
    case GHOSTTY_MOUSE_SHAPE_DEFAULT:
    case GHOSTTY_MOUSE_SHAPE_CONTEXT_MENU:
    case GHOSTTY_MOUSE_SHAPE_ZOOM_IN:
    case GHOSTTY_MOUSE_SHAPE_ZOOM_OUT:
    case GHOSTTY_MOUSE_SHAPE_MAX_VALUE:
        return Qt::ArrowCursor;
    case GHOSTTY_MOUSE_SHAPE_HELP:
        return Qt::WhatsThisCursor;
    case GHOSTTY_MOUSE_SHAPE_POINTER:
        return Qt::PointingHandCursor;
    case GHOSTTY_MOUSE_SHAPE_PROGRESS:
        return Qt::BusyCursor;
    case GHOSTTY_MOUSE_SHAPE_WAIT:
        return Qt::WaitCursor;
    case GHOSTTY_MOUSE_SHAPE_CELL:
    case GHOSTTY_MOUSE_SHAPE_CROSSHAIR:
        return Qt::CrossCursor;
    case GHOSTTY_MOUSE_SHAPE_VERTICAL_TEXT:
        return Qt::IBeamCursor;
    case GHOSTTY_MOUSE_SHAPE_ALIAS:
        return Qt::DragLinkCursor;
    case GHOSTTY_MOUSE_SHAPE_COPY:
        return Qt::DragCopyCursor;
    case GHOSTTY_MOUSE_SHAPE_MOVE:
    case GHOSTTY_MOUSE_SHAPE_ALL_SCROLL:
        return Qt::SizeAllCursor;
    case GHOSTTY_MOUSE_SHAPE_NO_DROP:
    case GHOSTTY_MOUSE_SHAPE_NOT_ALLOWED:
        return Qt::ForbiddenCursor;
    case GHOSTTY_MOUSE_SHAPE_GRAB:
        return Qt::OpenHandCursor;
    case GHOSTTY_MOUSE_SHAPE_GRABBING:
        return Qt::ClosedHandCursor;
    case GHOSTTY_MOUSE_SHAPE_COL_RESIZE:
        return Qt::SplitHCursor;
    case GHOSTTY_MOUSE_SHAPE_ROW_RESIZE:
        return Qt::SplitVCursor;
    case GHOSTTY_MOUSE_SHAPE_N_RESIZE:
    case GHOSTTY_MOUSE_SHAPE_S_RESIZE:
    case GHOSTTY_MOUSE_SHAPE_NS_RESIZE:
        return Qt::SizeVerCursor;
    case GHOSTTY_MOUSE_SHAPE_E_RESIZE:
    case GHOSTTY_MOUSE_SHAPE_W_RESIZE:
    case GHOSTTY_MOUSE_SHAPE_EW_RESIZE:
        return Qt::SizeHorCursor;
    case GHOSTTY_MOUSE_SHAPE_NE_RESIZE:
    case GHOSTTY_MOUSE_SHAPE_SW_RESIZE:
    case GHOSTTY_MOUSE_SHAPE_NESW_RESIZE:
        return Qt::SizeBDiagCursor;
    case GHOSTTY_MOUSE_SHAPE_NW_RESIZE:
    case GHOSTTY_MOUSE_SHAPE_SE_RESIZE:
    case GHOSTTY_MOUSE_SHAPE_NWSE_RESIZE:
        return Qt::SizeFDiagCursor;
    }
    return Qt::ArrowCursor;
}

/// The moment that the pictures of the terminal change next.
std::optional<std::chrono::steady_clock::time_point> advanceImageAnimations(GhosttyTerminal terminal)
{
    using std::chrono::milliseconds;
    using std::chrono::steady_clock;
    GhosttyKittyGraphics graphics = nullptr;
    const auto now = std::chrono::duration_cast<milliseconds>(steady_clock::now().time_since_epoch());
    std::uint64_t next = 0;
    if (ghostty_terminal_get(terminal, GHOSTTY_TERMINAL_DATA_KITTY_GRAPHICS, &graphics) != GHOSTTY_SUCCESS || graphics == nullptr
        || ghostty_kitty_graphics_animation_tick(graphics, static_cast<std::uint64_t>(now.count()), &next) != GHOSTTY_SUCCESS)
        return std::nullopt;
    return steady_clock::time_point { milliseconds { next } };
}

/// The color that the cell has itself, or the usual one.
QColor colorOf(GhosttyRenderStateRowCells cell, GhosttyRenderStateRowCellsData which, const QColor& usual)
{
    GhosttyColorRgb own {};
    return ghostty_render_state_row_cells_get(cell, which, &own) == GHOSTTY_SUCCESS ? color(own) : usual;
}

std::expected<TerminalCell, Failure> readCell(GhosttyRenderStateRowCells cell, const TerminalFrame& frame)
{
    GhosttyStyle style {};
    GhosttyCell raw = 0;
    auto wide = GHOSTTY_CELL_WIDE_NARROW;
    bool hyperlink = false;
    auto result = each(ghostty_render_state_row_cells_get, cell,
        { { GHOSTTY_RENDER_STATE_ROW_CELLS_DATA_STYLE, &style }, { GHOSTTY_RENDER_STATE_ROW_CELLS_DATA_RAW, &raw } });
    if (result == GHOSTTY_SUCCESS)
        result = each(ghostty_cell_get, raw, { { GHOSTTY_CELL_DATA_WIDE, &wide }, { GHOSTTY_CELL_DATA_HAS_HYPERLINK, &hyperlink } });
    if (result != GHOSTTY_SUCCESS)
        return ghosttyFailed(u"terminal cell", result);
    const auto has = [&style](GhosttyStyleFlags flag) { return (style.flags & flag) != 0; };
    TerminalCell read {
        .grapheme = {},
        .foreground = colorOf(cell, GHOSTTY_RENDER_STATE_ROW_CELLS_DATA_FG_COLOR, frame.foreground),
        .background = colorOf(cell, GHOSTTY_RENDER_STATE_ROW_CELLS_DATA_BG_COLOR, frame.background),
        .bold = has(GHOSTTY_STYLE_FLAG_BOLD),
        .italic = has(GHOSTTY_STYLE_FLAG_ITALIC),
        .strikethrough = has(GHOSTTY_STYLE_FLAG_STRIKETHROUGH),
        .overline = has(GHOSTTY_STYLE_FLAG_OVERLINE),
        .underline = GHOSTTY_STYLE_UNDERLINE(style),
        .width = static_cast<std::uint8_t>(wide == GHOSTTY_CELL_WIDE_WIDE ? 2 : wide == GHOSTTY_CELL_WIDE_NARROW ? 1 : 0),
        .hyperlink = hyperlink,
    };
    if (has(GHOSTTY_STYLE_FLAG_INVERSE))
        std::swap(read.foreground, read.background);
    if (has(GHOSTTY_STYLE_FLAG_FAINT))
        read.foreground.setAlpha(KODOSI_VT_FAINT_ALPHA);
    if (has(GHOSTTY_STYLE_FLAG_INVISIBLE))
        return read;
    const auto utf8 = bytesOf(u"grapheme", maximumGraphemeBytes, [cell](std::uint8_t* bytes, std::size_t size, std::size_t* written) {
        GhosttyBuffer buffer { .ptr = bytes, .cap = size, .len = 0 };
        const auto result = ghostty_render_state_row_cells_get(cell, GHOSTTY_RENDER_STATE_ROW_CELLS_DATA_GRAPHEMES_UTF8, &buffer);
        *written = buffer.len;
        return result;
    });
    if (!utf8)
        return std::unexpected(utf8.error());
    read.grapheme = QString::fromUtf8(*utf8);
    return read;
}

std::expected<TerminalRow, Failure> readRow(
    GhosttyRenderStateRowIterator row, GhosttyRenderStateRowCells cell, const TerminalFrame& frame)
{
    GhosttyRenderStateRowSelection selection = GHOSTTY_INIT_SIZED(GhosttyRenderStateRowSelection);
    const bool selected
        = ghostty_render_state_row_get(row, GHOSTTY_RENDER_STATE_ROW_DATA_SELECTION, &selection) == GHOSTTY_SUCCESS;
    GhosttyRow raw = 0;
    GhosttyRenderStateRowId id {};
    TerminalRow read;
    auto result = each(ghostty_render_state_row_get, row,
        { { GHOSTTY_RENDER_STATE_ROW_DATA_RAW, &raw }, { GHOSTTY_RENDER_STATE_ROW_DATA_ID, &id },
            { GHOSTTY_RENDER_STATE_ROW_DATA_CELLS, &cell } });
    if (result == GHOSTTY_SUCCESS)
        result = ghostty_row_get(raw, GHOSTTY_ROW_DATA_WRAP, &read.wrapped);
    if (result != GHOSTTY_SUCCESS)
        return ghosttyFailed(u"terminal row", result);
    read.id = std::to_array(id.bits);
    read.cells.reserve(frame.columns);
    for (std::uint16_t column = 0; ghostty_render_state_row_cells_next(cell); ++column) {
        auto shown = readCell(cell, frame);
        if (!shown)
            return std::unexpected(std::move(shown.error()));
        shown->selected = selected && column >= selection.start_x && column <= selection.end_x;
        read.cells.push_back(std::move(*shown));
    }
    return read;
}

/// The row of the earlier frame when the line only moved, or when the program wrote the same once more.
std::shared_ptr<const TerminalRow> kept(TerminalRow read, const TerminalFrame* earlier)
{
    if (earlier) {
        for (const auto& line : earlier->lines) {
            if (*line == read)
                return line;
        }
    }
    return std::make_shared<const TerminalRow>(std::move(read));
}

}

FrameRead beginFrame(GhosttyTerminal terminal, GhosttyRenderState renderState, TerminalImages& images,
    std::optional<std::chrono::steady_clock::time_point> holdUntil)
{
    auto frame = std::make_shared<TerminalFrame>();
    frame->refreshAt = holdUntil ? holdUntil : advanceImageAnimations(terminal);
    auto pointer = GHOSTTY_MOUSE_SHAPE_TEXT;
    auto result = ghostty_render_state_update(renderState, terminal);
    if (result == GHOSTTY_SUCCESS) {
        result = each(ghostty_terminal_get, terminal,
            { { GHOSTTY_TERMINAL_DATA_MOUSE_TRACKING, &frame->mouseTracking }, { GHOSTTY_TERMINAL_DATA_MOUSE_SHAPE, &pointer } });
    }
    if (result == GHOSTTY_SUCCESS && frame->mouseTracking) {
        const auto capture = ghostty_terminal_get(terminal, GHOSTTY_TERMINAL_DATA_MOUSE_SHIFT_CAPTURE, &frame->mouseShiftCapture);
        result = capture == GHOSTTY_NO_VALUE ? GHOSTTY_SUCCESS : capture;
    }
    if (result != GHOSTTY_SUCCESS)
        return ghosttyFailed(u"terminal view", result);
    frame->programPointer = programPointer(pointer);
    frame->images = images.capture(terminal, renderState);
    return frame;
}

FrameRead readRows(GhosttyRenderState renderState, std::shared_ptr<TerminalFrame> frame, const TerminalFrame* earlier)
{
    GhosttyRenderStateColors colors = GHOSTTY_INIT_SIZED(GhosttyRenderStateColors);
    GhosttyRenderStateCursor cursor = GHOSTTY_INIT_SIZED(GhosttyRenderStateCursor);
    auto result = each(ghostty_render_state_get, renderState,
        { { GHOSTTY_RENDER_STATE_DATA_COLS, &frame->columns }, { GHOSTTY_RENDER_STATE_DATA_ROWS, &frame->rows },
            { GHOSTTY_RENDER_STATE_DATA_COLORS, &colors }, { GHOSTTY_RENDER_STATE_DATA_CURSOR, &cursor } });
    if (result != GHOSTTY_SUCCESS)
        return ghosttyFailed(u"terminal grid", result);
    if (static_cast<qsizetype>(frame->columns) * frame->rows > KODOSI_VT_MOST_CELLS)
        return refused(Failure::Code::ResourceLimit, u"The terminal has more cells than Kodosi can show."_s);

    frame->foreground = color(colors.foreground);
    frame->background = color(colors.background);
    frame->cursorColor = color(colors.cursor_has_value ? colors.cursor : colors.foreground);
    frame->cursor = {
        .visible = cursor.visible && cursor.viewport_has_value,
        .blinking = cursor.blinking,
        .wideTail = cursor.wide_tail,
        .column = cursor.viewport_has_value ? cursor.viewport_x : std::uint16_t { 0 },
        .row = cursor.viewport_has_value ? cursor.viewport_y : std::uint16_t { 0 },
        .style = static_cast<TerminalCursorStyle>(cursor.visual_style),
    };
    // A cell without a color of its own has the usual one, so another usual color changes every row.
    const bool goesOn = earlier && earlier->columns == frame->columns && earlier->rows == frame->rows
        && earlier->foreground == frame->foreground && earlier->background == frame->background;
    if (goesOn)
        frame->lines = earlier->lines;
    else
        frame->lines.resize(frame->rows);

    RowIteratorHandle rows;
    RowCellsHandle cells;
    result = inOrder(
        [&] {
            const auto every = GHOSTTY_RENDER_STATE_DIRTY_FULL;
            return goesOn ? GHOSTTY_SUCCESS : ghostty_render_state_set(renderState, GHOSTTY_RENDER_STATE_OPT_DIRTY, &every);
        },
        [&] { return ghostty_render_state_row_iterator_new(nullptr, std::out_ptr(rows)); },
        [&] { return ghostty_render_state_row_cells_new(nullptr, std::out_ptr(cells)); },
        [&] {
            auto* row = rows.get();
            return ghostty_render_state_get(renderState, GHOSTTY_RENDER_STATE_DATA_ROW_ITERATOR, &row);
        });
    if (result != GHOSTTY_SUCCESS)
        return ghosttyFailed(u"terminal rows", result);
    for (std::uint16_t y = 0; ghostty_render_state_row_iterator_next_dirty(rows.get(), &y);) {
        auto read = readRow(rows.get(), cells.get(), *frame);
        if (!read)
            return std::unexpected(std::move(read.error()));
        if (y >= frame->rows || read->cells.size() != frame->columns)
            return refused(Failure::Code::GhosttyRejected, u"The terminal has another size than it says."_s);
        frame->lines[y] = kept(std::move(*read), earlier);
    }
    if (std::ranges::contains(frame->lines, nullptr))
        return refused(Failure::Code::GhosttyRejected, u"The terminal does not have as many rows as it says."_s);
    result = ghostty_render_state_clean(renderState);
    if (result != GHOSTTY_SUCCESS)
        return ghosttyFailed(u"render-state clean", result);
    return frame;
}

}
