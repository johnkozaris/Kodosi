#include "terminal/TerminalFrameReader.hpp"
#include "terminal/GhosttyCall.hpp"
#include "terminal/GhosttyHandle.hpp"

#include <iterator>
#include <memory>
#include <utility>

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

std::expected<QString, Failure> readGrapheme(const GhosttyRenderStateRowCells cells)
{
    const auto utf8 = bytesOf(u"grapheme", maximumGraphemeBytes,
        [cells](std::uint8_t* const bytes, const std::size_t size, std::size_t* const written) {
            GhosttyBuffer buffer {.ptr = bytes, .cap = size, .len = 0};
            const auto result = ghostty_render_state_row_cells_get(
                cells, GHOSTTY_RENDER_STATE_ROW_CELLS_DATA_GRAPHEMES_UTF8, &buffer);
            *written = buffer.len;
            return result;
        });
    if (!utf8) {
        return std::unexpected(utf8.error());
    }
    return QString::fromUtf8(*utf8);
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

std::optional<std::chrono::steady_clock::time_point> advanceImageAnimations(
    const GhosttyTerminal terminal)
{
    using std::chrono::milliseconds;
    using std::chrono::steady_clock;
    GhosttyKittyGraphics graphics = nullptr;
    const auto now = std::chrono::duration_cast<milliseconds>(
        steady_clock::now().time_since_epoch());
    std::uint64_t next = 0;
    if (ghostty_terminal_get(terminal, GHOSTTY_TERMINAL_DATA_KITTY_GRAPHICS, &graphics)
            != GHOSTTY_SUCCESS
        || graphics == nullptr
        || ghostty_kitty_graphics_animation_tick(
               graphics, static_cast<std::uint64_t>(now.count()), &next)
            != GHOSTTY_SUCCESS) {
        return std::nullopt;
    }
    return steady_clock::time_point {milliseconds {next}};
}

}

ViewCapture captureView(
    const GhosttyTerminal terminal,
    const GhosttyRenderState renderState,
    TerminalImages& images)
{
    const auto update = ghostty_render_state_update(renderState, terminal);
    if (update != GHOSTTY_SUCCESS) {
        return ghosttyFailed(u"render-state update", update);
    }
    GhosttyTerminalScrollbar scrollbar {};
    bool mouseTracking = false;
    GhosttyMouseShape mouseShape = GHOSTTY_MOUSE_SHAPE_TEXT;
    const GhosttyTerminalData keys[] {
        GHOSTTY_TERMINAL_DATA_SCROLLBAR,
        GHOSTTY_TERMINAL_DATA_MOUSE_TRACKING,
        GHOSTTY_TERMINAL_DATA_MOUSE_SHAPE,
    };
    void* values[] {&scrollbar, &mouseTracking, &mouseShape};
    const auto result = ghostty_terminal_get_multi(terminal, std::size(keys), keys, values, nullptr);
    if (result != GHOSTTY_SUCCESS) {
        return ghosttyFailed(u"terminal view metadata", result);
    }
    bool mouseShiftCapture = false;
    if (mouseTracking) {
        const auto capture = ghostty_terminal_get(
            terminal, GHOSTTY_TERMINAL_DATA_MOUSE_SHIFT_CAPTURE, &mouseShiftCapture);
        if (capture != GHOSTTY_SUCCESS && capture != GHOSTTY_NO_VALUE) {
            return ghosttyFailed(u"terminal shift capture", capture);
        }
    }
    return CapturedView {
        scrollbar,
        images.capture(terminal, renderState),
        std::nullopt,
        mouseTracking,
        mouseShiftCapture,
        programPointer(mouseShape),
    };
}

GhosttyTerminalKernel::Result buildFrame(
    const GhosttyRenderState renderState,
    const CapturedView& view,
    const std::uint64_t nextSequence,
    const std::uint64_t viewportRevision,
    const std::uint64_t displayRevision)
{
    std::uint16_t columns = 0;
    std::uint16_t rows = 0;
    GhosttyRenderStateColors colors = GHOSTTY_INIT_SIZED(GhosttyRenderStateColors);
    GhosttyRenderStateCursor cursor = GHOSTTY_INIT_SIZED(GhosttyRenderStateCursor);
    const GhosttyRenderStateData keys[] {
        GHOSTTY_RENDER_STATE_DATA_COLS,
        GHOSTTY_RENDER_STATE_DATA_ROWS,
        GHOSTTY_RENDER_STATE_DATA_COLORS,
        GHOSTTY_RENDER_STATE_DATA_CURSOR,
    };
    void* values[] {&columns, &rows, &colors, &cursor};
    std::size_t written = 0;
    const auto stateResult = ghostty_render_state_get_multi(
        renderState,
        std::size(keys),
        keys,
        values,
        &written);
    if (stateResult != GHOSTTY_SUCCESS || written != std::size(keys)) {
        return ghosttyFailed(u"render-state metadata", stateResult);
    }

    const auto cellCount = static_cast<std::uint64_t>(columns) * rows;
    if (cellCount > static_cast<std::uint64_t>(maximumVisibleCells)) {
        return refused(Failure::Code::ResourceLimit, QStringLiteral("Terminal viewport exceeds the native renderer cell limit."));
    }

    auto frame = std::make_shared<TerminalFrame>();
    frame->columns = columns;
    frame->rows = rows;
    frame->nextSequence = nextSequence;
    frame->viewportRevision = viewportRevision;
    frame->displayRevision = displayRevision;
    frame->foreground = color(colors.foreground);
    frame->background = color(colors.background);
    frame->cursorColor = color(
        colors.cursor_has_value ? colors.cursor : colors.foreground);
    frame->cursor = {
        .visible = cursor.visible && cursor.viewport_has_value,
        .blinking = cursor.blinking,
        .wideTail = cursor.wide_tail,
        .column = cursor.viewport_has_value ? cursor.viewport_x : std::uint16_t {0},
        .row = cursor.viewport_has_value ? cursor.viewport_y : std::uint16_t {0},
        .style = static_cast<TerminalCursorStyle>(cursor.visual_style),
    };
    frame->scroll = {
        .totalRows = view.scrollbar.total,
        .viewportOffset = view.scrollbar.offset,
        .viewportRows = view.scrollbar.len,
    };
    frame->images = view.images;
    frame->refreshAt = view.refreshAt;
    frame->mouseTracking = view.mouseTracking;
    frame->mouseShiftCapture = view.mouseShiftCapture;
    frame->programPointer = view.programPointer;
    frame->cells.reserve(static_cast<qsizetype>(cellCount));
    frame->wrappedRows.reserve(rows);

    RowIteratorHandle rowsIterator;
    auto result = ghostty_render_state_row_iterator_new(nullptr, std::out_ptr(rowsIterator));
    if (result != GHOSTTY_SUCCESS) {
        return ghosttyFailed(u"row iterator creation", result);
    }
    auto* iterator = rowsIterator.get();
    result = ghostty_render_state_get(
        renderState,
        GHOSTTY_RENDER_STATE_DATA_ROW_ITERATOR,
        &iterator);
    if (result != GHOSTTY_SUCCESS) {
        return ghosttyFailed(u"row iterator binding", result);
    }

    RowCellsHandle rowCells;
    result = ghostty_render_state_row_cells_new(nullptr, std::out_ptr(rowCells));
    if (result != GHOSTTY_SUCCESS) {
        return ghosttyFailed(u"cell iterator creation", result);
    }

    auto* cells = rowCells.get();
    std::uint16_t row = 0;
    while (ghostty_render_state_row_iterator_next(iterator)) {
        if (row >= rows) {
            return refused(Failure::Code::GhosttyRejected, QStringLiteral("Ghostty render state yielded too many rows."));
        }

        GhosttyRenderStateRowSelection selection =
            GHOSTTY_INIT_SIZED(GhosttyRenderStateRowSelection);
        const auto selectionResult = ghostty_render_state_row_get(
            iterator,
            GHOSTTY_RENDER_STATE_ROW_DATA_SELECTION,
            &selection);
        if (selectionResult != GHOSTTY_SUCCESS && selectionResult != GHOSTTY_NO_VALUE) {
            return ghosttyFailed(u"row selection", selectionResult);
        }

        GhosttyRow rawRow = 0;
        bool wrapped = false;
        result = ghostty_render_state_row_get(
            iterator,
            GHOSTTY_RENDER_STATE_ROW_DATA_RAW,
            &rawRow);
        if (result == GHOSTTY_SUCCESS) {
            result = ghostty_row_get(rawRow, GHOSTTY_ROW_DATA_WRAP, &wrapped);
        }
        if (result != GHOSTTY_SUCCESS) {
            return ghosttyFailed(u"row wrap", result);
        }
        frame->wrappedRows.push_back(wrapped);

        result = ghostty_render_state_row_get(
            iterator,
            GHOSTTY_RENDER_STATE_ROW_DATA_CELLS,
            &cells);
        if (result != GHOSTTY_SUCCESS) {
            return ghosttyFailed(u"row cells", result);
        }

        std::uint16_t column = 0;
        while (ghostty_render_state_row_cells_next(cells)) {
            if (column >= columns) {
                return refused(Failure::Code::GhosttyRejected, QStringLiteral("Ghostty render state yielded too many columns."));
            }

            auto grapheme = readGrapheme(cells);
            if (!grapheme) {
                return std::unexpected(grapheme.error());
            }

            GhosttyStyle style {};
            result = ghostty_render_state_row_cells_get(
                cells,
                GHOSTTY_RENDER_STATE_ROW_CELLS_DATA_STYLE,
                &style);
            if (result != GHOSTTY_SUCCESS) {
                return ghosttyFailed(u"cell style", result);
            }

            GhosttyColorRgb foreground {};
            const auto foregroundResult = ghostty_render_state_row_cells_get(
                cells,
                GHOSTTY_RENDER_STATE_ROW_CELLS_DATA_FG_COLOR,
                &foreground);
            if (foregroundResult != GHOSTTY_SUCCESS && foregroundResult != GHOSTTY_NO_VALUE) {
                return ghosttyFailed(u"cell foreground", foregroundResult);
            }

            GhosttyColorRgb background {};
            const auto backgroundResult = ghostty_render_state_row_cells_get(
                cells,
                GHOSTTY_RENDER_STATE_ROW_CELLS_DATA_BG_COLOR,
                &background);
            if (backgroundResult != GHOSTTY_SUCCESS && backgroundResult != GHOSTTY_NO_VALUE) {
                return ghosttyFailed(u"cell background", backgroundResult);
            }

            GhosttyCell rawCell = 0;
            result = ghostty_render_state_row_cells_get(
                cells,
                GHOSTTY_RENDER_STATE_ROW_CELLS_DATA_RAW,
                &rawCell);
            if (result != GHOSTTY_SUCCESS) {
                return ghosttyFailed(u"raw cell", result);
            }
            GhosttyCellWide wide = GHOSTTY_CELL_WIDE_NARROW;
            result = ghostty_cell_get(rawCell, GHOSTTY_CELL_DATA_WIDE, &wide);
            if (result != GHOSTTY_SUCCESS) {
                return ghosttyFailed(u"cell width", result);
            }
            bool hyperlink = false;
            result = ghostty_cell_get(rawCell, GHOSTTY_CELL_DATA_HAS_HYPERLINK, &hyperlink);
            if (result != GHOSTTY_SUCCESS) {
                return ghosttyFailed(u"cell hyperlink", result);
            }

            auto cellForeground = foregroundResult == GHOSTTY_SUCCESS
                ? color(foreground)
                : frame->foreground;
            auto cellBackground = backgroundResult == GHOSTTY_SUCCESS
                ? color(background)
                : frame->background;
            const auto styled = [&style](const GhosttyStyleFlags flag) {
                return (style.flags & flag) != 0;
            };
            if (styled(GHOSTTY_STYLE_FLAG_INVERSE)) {
                std::swap(cellForeground, cellBackground);
            }
            if (styled(GHOSTTY_STYLE_FLAG_FAINT)) {
                cellForeground.setAlpha(160);
            }

            frame->cells.push_back({
                .grapheme = styled(GHOSTTY_STYLE_FLAG_INVISIBLE) ? QString {} : *grapheme,
                .foreground = cellForeground,
                .background = cellBackground,
                .bold = styled(GHOSTTY_STYLE_FLAG_BOLD),
                .italic = styled(GHOSTTY_STYLE_FLAG_ITALIC),
                .invisible = styled(GHOSTTY_STYLE_FLAG_INVISIBLE),
                .strikethrough = styled(GHOSTTY_STYLE_FLAG_STRIKETHROUGH),
                .overline = styled(GHOSTTY_STYLE_FLAG_OVERLINE),
                .selected = selectionResult == GHOSTTY_SUCCESS
                    && column >= selection.start_x
                    && column <= selection.end_x,
                .underline = GHOSTTY_STYLE_UNDERLINE(style),
                .width = wide == GHOSTTY_CELL_WIDE_WIDE ? std::uint8_t {2}
                    : (wide == GHOSTTY_CELL_WIDE_NARROW ? std::uint8_t {1}
                                                       : std::uint8_t {0}),
                .hyperlink = hyperlink,
            });
            ++column;
        }
        if (column != columns) {
            return refused(Failure::Code::GhosttyRejected, QStringLiteral("Ghostty render row width does not match its metadata."));
        }
        ++row;
    }
    if (row != rows || frame->cells.size() != static_cast<qsizetype>(cellCount)) {
        return refused(Failure::Code::GhosttyRejected, QStringLiteral("Ghostty render grid dimensions do not match its metadata."));
    }

    result = ghostty_render_state_clean(renderState);
    if (result != GHOSTTY_SUCCESS) {
        return ghosttyFailed(u"render-state clean", result);
    }
    return frame;
}

GhosttyTerminalKernel::Result extractFrame(
    const GhosttyTerminal terminal,
    const GhosttyRenderState renderState,
    TerminalImages& images,
    const std::uint64_t nextSequence,
    const std::uint64_t viewportRevision,
    const std::uint64_t displayRevision,
    std::optional<std::chrono::steady_clock::time_point> holdUntil)
{
    const auto refreshAt = holdUntil ? holdUntil : advanceImageAnimations(terminal);
    auto view = captureView(terminal, renderState, images);
    if (!view) {
        return std::unexpected(view.error());
    }
    view->refreshAt = refreshAt;
    return buildFrame(renderState, *view, nextSequence, viewportRevision, displayRevision);
}

}
