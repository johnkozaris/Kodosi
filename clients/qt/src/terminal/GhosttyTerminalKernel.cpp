#include "terminal/GhosttyTerminalKernel.hpp"
#include "terminal/GhosttyCall.hpp"
#include "terminal/GhosttyHandle.hpp"
#include "terminal/TerminalFrameReader.hpp"

#include <ghostty/vt.h>
#include <kodosi_runtime.h>

#include <QByteArray>

#include <algorithm>
#include <array>
#include <cstddef>
#include <chrono>
#include <iterator>
#include <mutex>
#include <optional>
#include <utility>

namespace kodosi {
namespace {

constexpr std::chrono::seconds renderHoldLimit {1};
constexpr std::size_t maximumKeyBytes = 4'096;
constexpr std::size_t maximumHyperlinkBytes = 8'192;

using Failure = GhosttyTerminalKernel::Failure;

std::unexpected<Failure> needsCheckpoint(const QStringView action)
{
    return refused(Failure::Code::MissingCheckpoint, QStringLiteral("%1 requires a checkpoint.").arg(action));
}

static_assert(static_cast<int>(TerminalKeyAction::Release) == GHOSTTY_KEY_ACTION_RELEASE);
static_assert(static_cast<int>(TerminalKeyAction::Press) == GHOSTTY_KEY_ACTION_PRESS);
static_assert(static_cast<int>(TerminalKeyAction::Repeat) == GHOSTTY_KEY_ACTION_REPEAT);
static_assert(static_cast<int>(TerminalMouseAction::Press) == GHOSTTY_MOUSE_ACTION_PRESS);
static_assert(static_cast<int>(TerminalMouseAction::Release) == GHOSTTY_MOUSE_ACTION_RELEASE);
static_assert(static_cast<int>(TerminalMouseAction::Motion) == GHOSTTY_MOUSE_ACTION_MOTION);
static_assert(static_cast<int>(TerminalMouseButton::Left) == GHOSTTY_MOUSE_BUTTON_LEFT);
static_assert(static_cast<int>(TerminalMouseButton::Right) == GHOSTTY_MOUSE_BUTTON_RIGHT);
static_assert(static_cast<int>(TerminalMouseButton::Middle) == GHOSTTY_MOUSE_BUTTON_MIDDLE);
static_assert(static_cast<int>(TerminalMouseButton::WheelUp) == GHOSTTY_MOUSE_BUTTON_FOUR);
static_assert(static_cast<int>(TerminalMouseButton::WheelDown) == GHOSTTY_MOUSE_BUTTON_FIVE);

constexpr std::size_t maximumClipboardReads = 8;

bool isTextMime(const QByteArrayView mime)
{
    return mime == "text/plain" || mime == "text/plain;charset=utf-8" || mime == "UTF8_STRING"
        || mime == "TEXT" || mime == "STRING";
}

using TerminalHandle = GhosttyHandle<GhosttyTerminal, ghostty_terminal_free>;
using SnapshotDecoderHandle = GhosttyHandle<GhosttySnapshotDecoder, ghostty_snapshot_decoder_free>;
using RenderStateHandle = GhosttyHandle<GhosttyRenderState, ghostty_render_state_free>;
using KeyEncoderHandle = GhosttyHandle<GhosttyKeyEncoder, ghostty_key_encoder_free>;
using KeyEventHandle = GhosttyHandle<GhosttyKeyEvent, ghostty_key_event_free>;
using FormatterHandle = GhosttyHandle<GhosttyFormatter, ghostty_formatter_free>;
using MouseEncoderHandle = GhosttyHandle<GhosttyMouseEncoder, ghostty_mouse_encoder_free>;
using MouseEventHandle = GhosttyHandle<GhosttyMouseEvent, ghostty_mouse_event_free>;
using SelectionGestureEventHandle = GhosttyHandle<GhosttySelectionGestureEvent, ghostty_selection_gesture_event_free>;
using TrackedGridRefHandle = GhosttyHandle<GhosttyTrackedGridRef, ghostty_tracked_grid_ref_free>;

GhosttyMods ghosttyModifiers(const Qt::KeyboardModifiers modifiers)
{
    return static_cast<GhosttyMods>(
        (modifiers.testFlag(Qt::ShiftModifier) ? GHOSTTY_MODS_SHIFT : 0)
        | (modifiers.testFlag(Qt::ControlModifier) ? GHOSTTY_MODS_CTRL : 0)
        | (modifiers.testFlag(Qt::AltModifier) ? GHOSTTY_MODS_ALT : 0)
        | (modifiers.testFlag(Qt::MetaModifier) ? GHOSTTY_MODS_SUPER : 0));
}

GhosttyResult restoreSnapshotHistory(const GhosttySnapshotDecoder decoder, const std::size_t size)
{
    bool history = false;
    while (true) {
        std::size_t consumed = 0;
        auto result = ghostty_snapshot_decoder_get(
            decoder, GHOSTTY_SNAPSHOT_DECODER_DATA_SOURCE_OFFSET, &consumed);
        if (result != GHOSTTY_SUCCESS || (!history && consumed == size)) {
            return result;
        }
        result = ghostty_snapshot_decoder_next(decoder);
        if (result == GHOSTTY_NO_VALUE) {
            result = ghostty_snapshot_decoder_get(
                decoder, GHOSTTY_SNAPSHOT_DECODER_DATA_SOURCE_OFFSET, &consumed);
            if (result != GHOSTTY_SUCCESS) {
                return result;
            }
            return consumed == size ? GHOSTTY_SUCCESS : GHOSTTY_INVALID_VALUE;
        }
        if (result != GHOSTTY_SUCCESS) {
            return result;
        }
        GhosttySnapshotDecoderProgressKind kind {};
        result = ghostty_snapshot_decoder_get(
            decoder, GHOSTTY_SNAPSHOT_DECODER_DATA_PROGRESS_KIND, &kind);
        if (result != GHOSTTY_SUCCESS) {
            return result;
        }
        history = history || kind == GHOSTTY_SNAPSHOT_DECODER_PROGRESS_KIND_PAGE;
    }
}

GhosttyColorRgb ghosttyColor(const TerminalRgb color)
{
    return {color.red, color.green, color.blue};
}

GhosttyResult applyColors(const GhosttyTerminal terminal, const TerminalLook look)
{
    const auto& colors = terminalColors(look);
    const auto foreground = ghosttyColor(colors.foreground);
    const auto background = ghosttyColor(colors.background);
    const auto cursor = ghosttyColor(colors.cursor);
    auto result = ghostty_terminal_set(terminal, GHOSTTY_TERMINAL_OPT_COLOR_FOREGROUND, &foreground);
    if (result == GHOSTTY_SUCCESS) {
        result = ghostty_terminal_set(terminal, GHOSTTY_TERMINAL_OPT_COLOR_BACKGROUND, &background);
    }
    if (result == GHOSTTY_SUCCESS) {
        result = ghostty_terminal_set(terminal, GHOSTTY_TERMINAL_OPT_COLOR_CURSOR, &cursor);
    }
    std::array<GhosttyColorRgb, 256> palette {};
    if (result == GHOSTTY_SUCCESS) {
        result = ghostty_terminal_get(terminal, GHOSTTY_TERMINAL_DATA_COLOR_PALETTE_DEFAULT, palette.data());
    }
    if (result == GHOSTTY_SUCCESS) {
        std::ranges::transform(colors.ansi, palette.begin(), ghosttyColor);
        result = ghostty_terminal_set(terminal, GHOSTTY_TERMINAL_OPT_COLOR_PALETTE, palette.data());
    }
    return result;
}

std::expected<void, Failure> applySettings(
    const GhosttyTerminal terminal,
    const TerminalKernelSettings& settings)
{
    const auto cursorStyle = static_cast<GhosttyCursorStyle>(settings.cursorStyle);
    auto result = ghostty_terminal_set(
        terminal,
        GHOSTTY_TERMINAL_OPT_DEFAULT_CURSOR_STYLE,
        &cursorStyle);
    if (result != GHOSTTY_SUCCESS) {
        return ghosttyFailed(u"default cursor style", result);
    }
    const auto scrollbackBytes = terminalScrollbackByteBudget(settings.scrollbackLines);
    result = ghostty_terminal_set(
        terminal,
        GHOSTTY_TERMINAL_OPT_SCROLLBACK_MAX_BYTES,
        &scrollbackBytes);
    if (result != GHOSTTY_SUCCESS) {
        return ghosttyFailed(u"scrollback byte limit", result);
    }
    result = ghostty_terminal_set(
        terminal,
        GHOSTTY_TERMINAL_OPT_DEFAULT_CURSOR_BLINK,
        &settings.cursorBlink);
    if (result != GHOSTTY_SUCCESS) {
        return ghosttyFailed(u"default cursor blink", result);
    }
    result = ghostty_terminal_set(
        terminal,
        GHOSTTY_TERMINAL_OPT_SCROLLBACK_MAX_LINES,
        &settings.scrollbackLines);
    if (result != GHOSTTY_SUCCESS) {
        return ghosttyFailed(u"scrollback line limit", result);
    }
    result = applyColors(terminal, settings.look);
    if (result != GHOSTTY_SUCCESS) {
        return ghosttyFailed(u"terminal colors", result);
    }
    return {};
}

}

class GhosttyTerminalKernel::Impl final {
public:
    GhosttyResult installCallbacks(const GhosttyTerminal candidate)
    {
        auto result = ghostty_terminal_set(candidate, GHOSTTY_TERMINAL_OPT_USERDATA, this);
        if (result == GHOSTTY_SUCCESS) {
            result = ghostty_terminal_set(
                candidate,
                GHOSTTY_TERMINAL_OPT_WRITE_PTY,
                reinterpret_cast<const void*>(&Impl::recordClipboardRead));
        }
        if (result == GHOSTTY_SUCCESS) {
            result = ghostty_terminal_set(
                candidate,
                GHOSTTY_TERMINAL_OPT_CLIPBOARD_WRITE,
                reinterpret_cast<const void*>(&Impl::recordClipboardWrite));
        }
        if (result == GHOSTTY_SUCCESS) {
            result = ghostty_terminal_set(
                candidate,
                GHOSTTY_TERMINAL_OPT_CLIPBOARD_READ,
                reinterpret_cast<const void*>(&Impl::deferClipboardRead));
        }
        if (result == GHOSTTY_SUCCESS) {
            result = ghostty_terminal_set(
                candidate,
                GHOSTTY_TERMINAL_OPT_RENDER_HOLD,
                reinterpret_cast<const void*>(&Impl::receiveRenderHold));
        }
        return result;
    }

    static void recordClipboardWrite(
        const GhosttyTerminal,
        void* const userdata,
        const GhosttyClipboardWrite* const write)
    {
        if (userdata == nullptr || write == nullptr) {
            return;
        }
        std::optional<QString> text;
        if (write->contents_len == 0) {
            text = QString {};
        }
        for (std::size_t index = 0; !text && index < write->contents_len; ++index) {
            const auto& content = write->contents[index];
            if (isTextMime(QByteArrayView(content.mime.ptr, static_cast<qsizetype>(content.mime.len)))) {
                text = QString::fromUtf8(
                    QByteArrayView(content.data.ptr, static_cast<qsizetype>(content.data.len)));
            }
        }
        if (text) {
            appendClipboardOperation(static_cast<Impl*>(userdata)->clipboard, {
                .selection = write->location != GHOSTTY_CLIPBOARD_LOCATION_STANDARD,
                .write = std::move(text),
                .answerPrefix = {},
                .answerTerminator = {},
            });
        }
    }

    static void deferClipboardRead(const GhosttyTerminal, void* const, const GhosttyClipboardRead* const) {}

    static void recordClipboardRead(
        const GhosttyTerminal,
        void* const userdata,
        const std::uint8_t* const data,
        const std::size_t length)
    {
        const QByteArrayView answer(data, static_cast<qsizetype>(length));
        if (userdata == nullptr || answer.size() < 8 || !answer.startsWith("\x1b]52;")
            || answer.at(6) != ';') {
            return;
        }
        auto terminator = answer.sliced(7).toByteArray();
        if (terminator != "\x07" && terminator != "\x1b\\") {
            return;
        }
        appendClipboardOperation(static_cast<Impl*>(userdata)->clipboard, {
            .selection = answer.at(5) != 'c',
            .write = std::nullopt,
            .answerPrefix = answer.first(7).toByteArray(),
            .answerTerminator = std::move(terminator),
        });
    }

    static void receiveRenderHold(
        const GhosttyTerminal terminal,
        void* const userdata,
        const bool held)
    {
        if (userdata == nullptr) {
            return;
        }
        auto& impl = *static_cast<Impl*>(userdata);
        if (!held) {
            impl.holdUntil.reset();
            return;
        }
        // The program may never write again. The held frame must wake the view on its own.
        impl.holdUntil = std::chrono::steady_clock::now() + renderHoldLimit;
        auto view = captureView(terminal, impl.renderState.get(), impl.images);
        if (view)
            view->refreshAt = impl.holdUntil;
        impl.heldView = std::move(view);
    }

    Result present(Result frame)
    {
        if (!frame) {
            failed = true;
            return frame;
        }
        outputPending = false;
        outputHeldView.reset();
        currentFrame = *frame;
        return frame;
    }

    Result captureFrame()
    {
        return present(extractFrame(terminal.get(), renderState.get(), images, nextSequence,
            viewportRevision, displayRevision, holdUntil));
    }

    Result repaint()
    {
        ++displayRevision;
        return captureFrame();
    }

    Result outputFrame()
    {
        if (!holdUntil || !outputHeldView)
            return captureFrame();
        if (!*outputHeldView)
            return present(std::unexpected(outputHeldView->error()));
        return present(buildFrame(renderState.get(), **outputHeldView, nextSequence,
            viewportRevision, displayRevision));
    }

    [[nodiscard]] bool ready() const { return terminal != nullptr && !failed; }

    /// What the terminal holds is not known any more. Only a new checkpoint helps.
    std::unexpected<Failure> broken(const QStringView operation, const GhosttyResult result)
    {
        failed = true;
        return ghosttyFailed(operation, result);
    }

    std::expected<void, Failure> releaseExpiredRenderHold()
    {
        if (!holdUntil || std::chrono::steady_clock::now() < *holdUntil)
            return {};
        holdUntil.reset();
        const GhosttyTerminalModeConfig synchronizedOutput {
            .mode = GHOSTTY_MODE_SYNCHRONIZED_OUTPUT,
            .value = false,
        };
        const auto result = ghostty_terminal_set(terminal.get(), GHOSTTY_TERMINAL_OPT_MODE, &synchronizedOutput);
        if (result != GHOSTTY_SUCCESS)
            return broken(u"render hold release", result);
        return {};
    }

    void forgetSelection()
    {
        selectionAnchor.reset();
        selectionEndpoint.reset();
        selectionRectangular = false;
    }

    /// The cell that a person points at. The frame that they look at can be gone already.
    std::expected<GhosttyGridRef, Failure> cellAt(
        const std::uint64_t revision,
        const std::uint16_t column,
        const std::uint16_t row) const
    {
        if (!ready()) {
            return needsCheckpoint(u"A terminal cell");
        }
        GhosttyPoint point {};
        point.tag = GHOSTTY_POINT_TAG_VIEWPORT;
        point.value.coordinate = {column, row};
        GhosttyGridRef cell {};
        if (revision != viewportRevision || column >= currentFrame->columns || row >= currentFrame->rows
            || ghostty_terminal_grid_ref(terminal.get(), point, &cell) != GHOSTTY_SUCCESS) {
            return refused(Failure::Code::StaleFrame, QStringLiteral("The terminal does not show that cell now."));
        }
        return cell;
    }

    GhosttyResult track(TrackedGridRefHandle& handle, const GhosttyGridRef& ref)
    {
        GhosttyPoint point {};
        point.tag = GHOSTTY_POINT_TAG_SCREEN;
        auto result = ghostty_terminal_point_from_grid_ref(
            terminal.get(), &ref, GHOSTTY_POINT_TAG_SCREEN, &point.value.coordinate);
        if (result != GHOSTTY_SUCCESS) {
            return result;
        }
        if (handle != nullptr) {
            return ghostty_tracked_grid_ref_set(handle.get(), terminal.get(), point);
        }
        return ghostty_terminal_grid_ref_track(terminal.get(), point, std::out_ptr(handle));
    }

    GhosttyResult installSelection(const GhosttySelection* selection)
    {
        if (selection == nullptr) {
            forgetSelection();
            return ghostty_terminal_set(terminal.get(), GHOSTTY_TERMINAL_OPT_SELECTION, nullptr);
        }
        auto result = track(selectionAnchor, selection->start);
        if (result == GHOSTTY_SUCCESS) {
            result = track(selectionEndpoint, selection->end);
        }
        if (result != GHOSTTY_SUCCESS) {
            forgetSelection();
            return result;
        }
        selectionRectangular = selection->rectangle;
        return refreshSelection();
    }

    GhosttyResult prepareGesture()
    {
        auto result = gesture == nullptr ? ghostty_selection_gesture_new(nullptr, &gesture) : GHOSTTY_SUCCESS;
        const std::array events {
            std::pair {&pressEvent, GHOSTTY_SELECTION_GESTURE_EVENT_TYPE_PRESS},
            std::pair {&dragEvent, GHOSTTY_SELECTION_GESTURE_EVENT_TYPE_DRAG},
            std::pair {&releaseEvent, GHOSTTY_SELECTION_GESTURE_EVENT_TYPE_RELEASE},
        };
        for (const auto& [event, type] : events) {
            if (result == GHOSTTY_SUCCESS && !*event) {
                result = ghostty_selection_gesture_event_new(nullptr, std::out_ptr(*event), type);
            }
        }
        return result;
    }

    void resetGesture()
    {
        ghostty_selection_gesture_reset(gesture, terminal.get());
        pressing = false;
    }

    Result applyGesture(const GhosttySelectionGestureEvent event)
    {
        GhosttySelection selection {};
        auto result = ghostty_selection_gesture_event(gesture, terminal.get(), event, &selection);
        if (result == GHOSTTY_SUCCESS) {
            result = installSelection(&selection);
        } else if (result == GHOSTTY_NO_VALUE) {
            result = installSelection(nullptr);
        }
        if (result != GHOSTTY_SUCCESS) {
            return ghosttyFailed(u"selection install", result);
        }
        return repaint();
    }

    GhosttyResult refreshSelection()
    {
        if (selectionAnchor == nullptr || selectionEndpoint == nullptr) {
            return GHOSTTY_SUCCESS;
        }
        GhosttySelection selection {};
        auto result = ghostty_tracked_grid_ref_snapshot(
            selectionAnchor.get(),
            &selection.start);
        if (result == GHOSTTY_SUCCESS) {
            result = ghostty_tracked_grid_ref_snapshot(
                selectionEndpoint.get(),
                &selection.end);
        }
        if (result == GHOSTTY_NO_VALUE) {
            return installSelection(nullptr);
        }
        if (result != GHOSTTY_SUCCESS) {
            return result;
        }
        selection.rectangle = selectionRectangular;
        return ghostty_terminal_set(
            terminal.get(),
            GHOSTTY_TERMINAL_OPT_SELECTION,
            &selection);
    }

    ~Impl()
    {
        ghostty_selection_gesture_free(gesture, terminal.get());
    }

    mutable std::mutex mutex;
    TerminalHandle terminal;
    RenderStateHandle renderState;
    TerminalImages images;
    KeyEncoderHandle keyEncoder;
    MouseEncoderHandle mouseEncoder;
    TrackedGridRefHandle selectionAnchor;
    TrackedGridRefHandle selectionEndpoint;
    GhosttySelectionGesture gesture = nullptr;
    SelectionGestureEventHandle pressEvent;
    SelectionGestureEventHandle dragEvent;
    SelectionGestureEventHandle releaseEvent;
    std::uint64_t nextSequence = 0;
    std::uint64_t viewportRevision = 0;
    std::uint64_t displayRevision = 0;
    Frame currentFrame;
    bool outputPending = false;
    std::optional<std::chrono::steady_clock::time_point> holdUntil;
    std::optional<ViewCapture> heldView;
    std::optional<ViewCapture> outputHeldView;
    TerminalKernelSettings settings;
    TerminalClipboardOperations clipboard;
    bool selectionRectangular = false;
    bool pressing = false;
    bool failed = false;
};

GhosttyTerminalKernel::GhosttyTerminalKernel(TerminalKernelSettings settings)
    : m_impl(std::make_unique<Impl>())
{
    m_impl->settings = settings;
}

GhosttyTerminalKernel::~GhosttyTerminalKernel() = default;

GhosttyTerminalKernel::Result GhosttyTerminalKernel::installCheckpoint(
    const TerminalCheckpoint& checkpoint)
{
    if (checkpoint.rows == 0 || checkpoint.columns == 0
        || checkpoint.snapshot.isEmpty()
        || checkpoint.snapshot.size() > KODOSI_TERMINAL_SNAPSHOT_MAX_BYTES
        || static_cast<std::uint64_t>(checkpoint.rows) * checkpoint.columns
            > static_cast<std::uint64_t>(maximumVisibleCells)) {
        return refused(Failure::Code::ResourceLimit, QStringLiteral("Checkpoint dimensions or snapshot size are invalid."));
    }

    std::scoped_lock lock(m_impl->mutex);
    TerminalHandle candidateTerminal;
    SnapshotDecoderHandle decoder;
    const auto snapshotSize = static_cast<std::size_t>(checkpoint.snapshot.size());
    auto result = ghostty_snapshot_decoder_new_buf(
        nullptr,
        std::out_ptr(decoder),
        reinterpret_cast<const std::uint8_t*>(checkpoint.snapshot.constData()),
        snapshotSize);
    if (result != GHOSTTY_SUCCESS || decoder == nullptr) {
        return ghosttyFailed(u"snapshot decoder creation", result);
    }
    const bool compressHistory = true;
    result = ghostty_snapshot_decoder_set(
        decoder.get(),
        GHOSTTY_SNAPSHOT_DECODER_OPT_COMPRESS_HISTORY,
        &compressHistory);
    if (result != GHOSTTY_SUCCESS) {
        return ghosttyFailed(u"snapshot history compression", result);
    }
    const std::uint64_t imageStorageLimit = KODOSI_TERMINAL_IMAGE_STORAGE_MAX_BYTES;
    result = ghostty_snapshot_decoder_set(
        decoder.get(),
        GHOSTTY_SNAPSHOT_DECODER_OPT_KITTY_IMAGE_STORAGE_LIMIT,
        &imageStorageLimit);
    if (result != GHOSTTY_SUCCESS) {
        return ghosttyFailed(u"snapshot image storage", result);
    }
    result = ghostty_snapshot_decoder_ready(decoder.get(), std::out_ptr(candidateTerminal));
    if (result != GHOSTTY_SUCCESS || candidateTerminal == nullptr) {
        return ghosttyFailed(u"snapshot restore", result);
    }
    result = restoreSnapshotHistory(decoder.get(), snapshotSize);
    if (result != GHOSTTY_SUCCESS) {
        return ghosttyFailed(u"snapshot history restore", result);
    }
    result = ghostty_terminal_set(
        candidateTerminal.get(),
        GHOSTTY_TERMINAL_OPT_KITTY_IMAGE_STORAGE_LIMIT,
        &imageStorageLimit);
    if (result != GHOSTTY_SUCCESS) {
        return ghosttyFailed(u"Kitty image storage", result);
    }
    const bool glyphProtocolEnabled = false;
    result = ghostty_terminal_set(
        candidateTerminal.get(),
        GHOSTTY_TERMINAL_OPT_GLYPH_PROTOCOL,
        &glyphProtocolEnabled);
    if (result != GHOSTTY_SUCCESS) {
        return ghosttyFailed(u"disable Glyph Protocol", result);
    }
    result = m_impl->installCallbacks(candidateTerminal.get());
    if (result != GHOSTTY_SUCCESS) {
        return ghosttyFailed(u"terminal callbacks", result);
    }

    const bool resizePullsScrollback = !checkpoint.console;
    result = ghostty_terminal_set(
        candidateTerminal.get(),
        GHOSTTY_TERMINAL_OPT_RESIZE_PULL_SCROLLBACK,
        &resizePullsScrollback);
    if (result != GHOSTTY_SUCCESS) {
        return ghosttyFailed(u"console resize rule", result);
    }
    if (auto configured = applySettings(candidateTerminal.get(), m_impl->settings);
        !configured) {
        return std::unexpected(std::move(configured.error()));
    }

    RenderStateHandle candidateRenderState;
    result = ghostty_render_state_new(nullptr, std::out_ptr(candidateRenderState));
    if (result != GHOSTTY_SUCCESS || candidateRenderState == nullptr) {
        return ghosttyFailed(u"render-state creation", result);
    }
    const auto viewportRevision = m_impl->viewportRevision + 1;
    const auto displayRevision = m_impl->displayRevision + 1;
    TerminalImages candidateImages;
    auto candidateFrame = extractFrame(
        candidateTerminal.get(),
        candidateRenderState.get(),
        candidateImages,
        checkpoint.nextSequence,
        viewportRevision,
        displayRevision);
    if (!candidateFrame) {
        return candidateFrame;
    }
    if ((*candidateFrame)->rows != checkpoint.rows
        || (*candidateFrame)->columns != checkpoint.columns) {
        return refused(Failure::Code::GhosttyRejected, QStringLiteral("Snapshot dimensions do not match callback metadata."));
    }
    KeyEncoderHandle candidateKeyEncoder;
    result = ghostty_key_encoder_new(nullptr, std::out_ptr(candidateKeyEncoder));
    if (result != GHOSTTY_SUCCESS || candidateKeyEncoder == nullptr) {
        return ghosttyFailed(u"key encoder creation", result);
    }
    MouseEncoderHandle candidateMouseEncoder;
    result = ghostty_mouse_encoder_new(nullptr, std::out_ptr(candidateMouseEncoder));
    if (result != GHOSTTY_SUCCESS || candidateMouseEncoder == nullptr) {
        return ghosttyFailed(u"mouse encoder creation", result);
    }

    m_impl->resetGesture();
    m_impl->terminal.swap(candidateTerminal);
    m_impl->renderState.swap(candidateRenderState);
    std::swap(m_impl->images, candidateImages);
    m_impl->keyEncoder.swap(candidateKeyEncoder);
    m_impl->mouseEncoder.swap(candidateMouseEncoder);
    m_impl->forgetSelection();
    m_impl->nextSequence = checkpoint.nextSequence;
    m_impl->viewportRevision = viewportRevision;
    m_impl->displayRevision = displayRevision;
    m_impl->currentFrame = *candidateFrame;
    m_impl->outputPending = false;
    m_impl->holdUntil.reset();
    m_impl->heldView.reset();
    m_impl->outputHeldView.reset();
    m_impl->clipboard.clear();
    m_impl->failed = false;
    return m_impl->currentFrame;
}

std::expected<bool, Failure> GhosttyTerminalKernel::writeData(const TerminalData& data)
{
    std::scoped_lock lock(m_impl->mutex);
    if (!m_impl->ready())
        return needsCheckpoint(u"Raw terminal data");
    if (data.sequence != m_impl->nextSequence) {
        return refused(Failure::Code::SequenceMismatch, QStringLiteral("Raw terminal data is not the next contiguous frame."));
    }

    ghostty_terminal_vt_write(
        m_impl->terminal.get(),
        reinterpret_cast<const std::uint8_t*>(data.bytes.constData()),
        static_cast<std::size_t>(data.bytes.size()));
    bool processingFailed = false;
    const auto status = ghostty_terminal_get(
        m_impl->terminal.get(),
        GHOSTTY_TERMINAL_DATA_VT_PROCESSING_ERROR,
        &processingFailed);
    if (status != GHOSTTY_SUCCESS || processingFailed) {
        return m_impl->broken(u"terminal write", status);
    }
    if (const auto result = m_impl->refreshSelection(); result != GHOSTTY_SUCCESS) {
        return m_impl->broken(u"selection refresh", result);
    }
    if (auto released = m_impl->releaseExpiredRenderHold(); !released)
        return std::unexpected(std::move(released.error()));
    auto heldView = std::exchange(m_impl->heldView, std::nullopt);

    ++m_impl->nextSequence;
    if (m_impl->holdUntil && !heldView) {
        return false;
    }
    ++m_impl->viewportRevision;
    ++m_impl->displayRevision;
    m_impl->outputPending = true;
    m_impl->outputHeldView = std::move(heldView);
    return true;
}

GhosttyTerminalKernel::Result GhosttyTerminalKernel::latestFrame()
{
    std::scoped_lock lock(m_impl->mutex);
    if (m_impl->terminal == nullptr) {
        return needsCheckpoint(u"The terminal frame");
    }
    if (m_impl->failed || !m_impl->outputPending) {
        return m_impl->currentFrame;
    }
    return m_impl->outputFrame();
}

TerminalClipboardOperations GhosttyTerminalKernel::takeClipboardOperations()
{
    std::scoped_lock lock(m_impl->mutex);
    return std::exchange(m_impl->clipboard, {});
}

void appendClipboardOperation(
    TerminalClipboardOperations& operations,
    TerminalClipboardOperation operation)
{
    if (operation.write) {
        // Keep the last write to each clipboard in order. A read observes the preceding writes.
        const auto previous = std::find_if(operations.rbegin(), operations.rend(), [&](const auto& queued) {
            return !queued.write || queued.selection == operation.selection;
        });
        if (previous != operations.rend() && previous->write)
            operations.erase(std::prev(previous.base()));
    } else if (std::ranges::count_if(operations, [](const auto& queued) { return !queued.write; })
            >= static_cast<std::ptrdiff_t>(maximumClipboardReads)) {
        return;
    }
    operations.push_back(std::move(operation));
}

GhosttyTerminalKernel::Result GhosttyTerminalKernel::applyResize(
    const std::uint64_t atSequence,
    const std::uint16_t rows,
    const std::uint16_t columns,
    const std::uint32_t cellWidth,
    const std::uint32_t cellHeight)
{
    std::scoped_lock lock(m_impl->mutex);
    if (!m_impl->ready())
        return needsCheckpoint(u"Terminal resize");
    if (rows == 0 || columns == 0 || atSequence != m_impl->nextSequence) {
        return refused(Failure::Code::SequenceMismatch, QStringLiteral("Terminal resize does not match the current sequence boundary."));
    }

    m_impl->resetGesture();
    const auto result = ghostty_terminal_resize(
        m_impl->terminal.get(),
        columns,
        rows,
        cellWidth,
        cellHeight);
    if (result != GHOSTTY_SUCCESS) {
        return ghosttyFailed(u"terminal resize", result);
    }
    if (const auto result = m_impl->refreshSelection(); result != GHOSTTY_SUCCESS) {
        return m_impl->broken(u"selection refresh", result);
    }
    ++m_impl->viewportRevision;
    return m_impl->repaint();
}

std::expected<QByteArray, Failure> GhosttyTerminalKernel::encodeKey(
    TerminalKeyEvent keyEvent)
{
    std::scoped_lock lock(m_impl->mutex);
    if (!m_impl->ready())
        return needsCheckpoint(u"Terminal key input");
    auto result = ghostty_key_encoder_set_from_terminal(
        m_impl->keyEncoder.get(),
        m_impl->terminal.get());
    if (result != GHOSTTY_SUCCESS) {
        return ghosttyFailed(u"key encoder configuration", result);
    }
    KeyEventHandle event;
    result = ghostty_key_event_new(nullptr, std::out_ptr(event));
    if (result != GHOSTTY_SUCCESS || event == nullptr) {
        return ghosttyFailed(u"key event creation", result);
    }
    ghostty_key_event_set_action(event.get(), static_cast<GhosttyKeyAction>(keyEvent.action));
    ghostty_key_event_set_key(event.get(), static_cast<GhosttyKey>(keyEvent.key.name));
    ghostty_key_event_set_mods(event.get(), ghosttyModifiers(keyEvent.modifiers));
    const auto utf8 = keyEvent.text.toUtf8();
    if (!utf8.isEmpty()) {
        ghostty_key_event_set_utf8(
            event.get(),
            {
                .ptr = reinterpret_cast<const std::uint8_t*>(utf8.constData()),
                .len = static_cast<std::size_t>(utf8.size()),
            });
    }
    if (keyEvent.key.character != 0) {
        ghostty_key_event_set_unshifted_codepoint(event.get(), keyEvent.key.character);
    }

    return bytesOf(
        u"key encoding",
        maximumKeyBytes,
        ghostty_key_encoder_encode,
        m_impl->keyEncoder.get(),
        event.get());
}

std::expected<QByteArray, Failure> GhosttyTerminalKernel::encodePaste(
    QByteArray text)
{
    std::scoped_lock lock(m_impl->mutex);
    if (!m_impl->ready())
        return needsCheckpoint(u"Terminal paste");
    if (text.isEmpty()) {
        return QByteArray {};
    }

    GhosttyTerminalModeConfig bracketed {
        .mode = GHOSTTY_MODE_BRACKETED_PASTE,
        .value = false,
    };
    auto result = ghostty_terminal_get(
        m_impl->terminal.get(),
        GHOSTTY_TERMINAL_DATA_MODE,
        &bracketed);
    if (result != GHOSTTY_SUCCESS) {
        return ghosttyFailed(u"bracketed paste mode", result);
    }

    return bytesOf(
        u"paste encoding",
        KODOSI_MAX_FRAME_BYTES,
        ghostty_paste_encode,
        text.data(),
        static_cast<std::size_t>(text.size()),
        bracketed.value);
}

std::expected<QByteArray, Failure> GhosttyTerminalKernel::encodeMouse(
    TerminalMouseEvent mouseEvent)
{
    std::scoped_lock lock(m_impl->mutex);
    if (!m_impl->ready())
        return needsCheckpoint(u"Terminal mouse input");

    auto result = ghostty_mouse_encoder_set_from_terminal(
        m_impl->mouseEncoder.get(),
        m_impl->terminal.get());
    if (result != GHOSTTY_SUCCESS) {
        return ghosttyFailed(u"mouse encoder configuration", result);
    }
    const GhosttyMouseEncoderSize size {
        .size = sizeof(GhosttyMouseEncoderSize),
        .screen_width = mouseEvent.screenWidth,
        .screen_height = mouseEvent.screenHeight,
        .cell_width = mouseEvent.cellWidth,
        .cell_height = mouseEvent.cellHeight,
        .padding_top = 0,
        .padding_bottom = 0,
        .padding_right = 0,
        .padding_left = 0,
    };
    ghostty_mouse_encoder_set(
        m_impl->mouseEncoder.get(),
        GHOSTTY_MOUSE_ENCODER_OPT_SIZE,
        &size);
    ghostty_mouse_encoder_set(
        m_impl->mouseEncoder.get(),
        GHOSTTY_MOUSE_ENCODER_OPT_ANY_BUTTON_PRESSED,
        &mouseEvent.anyButtonPressed);
    const bool trackLastCell = true;
    ghostty_mouse_encoder_set(
        m_impl->mouseEncoder.get(),
        GHOSTTY_MOUSE_ENCODER_OPT_TRACK_LAST_CELL,
        &trackLastCell);

    MouseEventHandle event;
    result = ghostty_mouse_event_new(nullptr, std::out_ptr(event));
    if (result != GHOSTTY_SUCCESS || event == nullptr) {
        return ghosttyFailed(u"mouse event creation", result);
    }
    ghostty_mouse_event_set_action(event.get(), static_cast<GhosttyMouseAction>(mouseEvent.action));
    if (mouseEvent.button != TerminalMouseButton::None) {
        ghostty_mouse_event_set_button(event.get(), static_cast<GhosttyMouseButton>(mouseEvent.button));
    }
    ghostty_mouse_event_set_mods(event.get(), ghosttyModifiers(mouseEvent.modifiers));
    ghostty_mouse_event_set_position(
        event.get(),
        {
            .x = mouseEvent.x,
            .y = mouseEvent.y,
        });

    return bytesOf(
        u"mouse encoding",
        KODOSI_MAX_FRAME_BYTES,
        ghostty_mouse_encoder_encode,
        m_impl->mouseEncoder.get(),
        event.get());
}

GhosttyTerminalKernel::Result GhosttyTerminalKernel::scroll(const TerminalScroll scroll)
{
    std::scoped_lock lock(m_impl->mutex);
    if (!m_impl->ready())
        return needsCheckpoint(u"Terminal scrolling");
    GhosttyTerminalScrollViewport move {};
    switch (scroll.by) {
    case TerminalScroll::By::Rows:
        move.tag = GHOSTTY_TERMINAL_SCROLL_VIEWPORT_DELTA;
        move.value.delta = scroll.count;
        break;
    case TerminalScroll::By::Prompts:
        move.tag = GHOSTTY_TERMINAL_SCROLL_VIEWPORT_DELTA_PROMPT;
        move.value.delta_prompt = scroll.count;
        break;
    case TerminalScroll::By::ToTop:
        move.tag = GHOSTTY_TERMINAL_SCROLL_VIEWPORT_TOP;
        break;
    case TerminalScroll::By::ToBottom:
        move.tag = GHOSTTY_TERMINAL_SCROLL_VIEWPORT_BOTTOM;
        break;
    }
    const auto terminal = m_impl->terminal.get();
    GhosttyTerminalScrollbar before {};
    GhosttyTerminalScrollbar after {};
    auto result = ghostty_terminal_get(terminal, GHOSTTY_TERMINAL_DATA_SCROLLBAR, &before);
    if (result == GHOSTTY_SUCCESS) {
        ghostty_terminal_scroll_viewport(terminal, move);
        result = ghostty_terminal_get(terminal, GHOSTTY_TERMINAL_DATA_SCROLLBAR, &after);
    }
    if (result != GHOSTTY_SUCCESS) {
        return m_impl->broken(u"terminal scrollbar", result);
    }
    if (after.offset == before.offset) {
        return m_impl->currentFrame;
    }
    result = m_impl->refreshSelection();
    if (result != GHOSTTY_SUCCESS) {
        return m_impl->broken(u"selection refresh", result);
    }
    ++m_impl->viewportRevision;
    return m_impl->repaint();
}

std::expected<QString, Failure> GhosttyTerminalKernel::linkAt(
    const std::uint64_t viewportRevision,
    const std::uint16_t column,
    const std::uint16_t row)
{
    std::scoped_lock lock(m_impl->mutex);
    const auto cell = m_impl->cellAt(viewportRevision, column, row);
    if (!cell) {
        return std::unexpected(cell.error());
    }
    const auto uri = bytesOf(u"link", maximumHyperlinkBytes, ghostty_grid_ref_hyperlink_uri, &*cell);
    if (!uri) {
        return std::unexpected(uri.error());
    }
    const auto link = QString::fromUtf8(*uri);
    if (link.toUtf8() != *uri) {
        return refused(Failure::Code::GhosttyRejected, QStringLiteral("Terminal link URI is not valid UTF-8."));
    }
    return link;
}

GhosttyTerminalKernel::Result GhosttyTerminalKernel::pressSelection(
    const std::uint64_t viewportRevision,
    const TerminalSelectionPress& press)
{
    std::scoped_lock lock(m_impl->mutex);
    const auto cell = m_impl->cellAt(viewportRevision, press.pointer.column, press.pointer.row);
    if (!cell) {
        return std::unexpected(cell.error());
    }
    auto result = m_impl->prepareGesture();
    const GhosttySurfacePosition position {press.pointer.x, press.pointer.y};
    const GhosttySelectionGestureBehaviors behaviors {
        GHOSTTY_SELECTION_GESTURE_BEHAVIOR_CELL,
        GHOSTTY_SELECTION_GESTURE_BEHAVIOR_WORD,
        press.output ? GHOSTTY_SELECTION_GESTURE_BEHAVIOR_OUTPUT : GHOSTTY_SELECTION_GESTURE_BEHAVIOR_LINE,
    };
    const auto event = m_impl->pressEvent.get();
    const std::array<std::pair<GhosttySelectionGestureEventOption, const void*>, 6> options {{
        {GHOSTTY_SELECTION_GESTURE_EVENT_OPT_REF, &*cell},
        {GHOSTTY_SELECTION_GESTURE_EVENT_OPT_POSITION, &position},
        {GHOSTTY_SELECTION_GESTURE_EVENT_OPT_TIME_NS, press.timeNs == 0 ? nullptr : &press.timeNs},
        {GHOSTTY_SELECTION_GESTURE_EVENT_OPT_REPEAT_INTERVAL_NS, &press.repeatIntervalNs},
        {GHOSTTY_SELECTION_GESTURE_EVENT_OPT_REPEAT_DISTANCE, &press.repeatDistance},
        {GHOSTTY_SELECTION_GESTURE_EVENT_OPT_BEHAVIORS, &behaviors},
    }};
    for (const auto& [option, value] : options) {
        if (result == GHOSTTY_SUCCESS) {
            result = ghostty_selection_gesture_event_set(event, option, value);
        }
    }
    if (result != GHOSTTY_SUCCESS) {
        return ghosttyFailed(u"selection press", result);
    }
    auto pressed = m_impl->applyGesture(event);
    m_impl->pressing = pressed.has_value();
    return pressed;
}

GhosttyTerminalKernel::Result GhosttyTerminalKernel::dragSelection(
    const std::uint64_t viewportRevision,
    const TerminalSelectionDrag& drag)
{
    std::scoped_lock lock(m_impl->mutex);
    const auto cell = m_impl->cellAt(viewportRevision, drag.pointer.column, drag.pointer.row);
    if (!cell) {
        return std::unexpected(cell.error());
    }
    if (!m_impl->pressing) {
        return refused(Failure::Code::StaleFrame, QStringLiteral("The terminal changed since the selection began."));
    }
    const GhosttySurfacePosition position {drag.pointer.x, drag.pointer.y};
    const GhosttySelectionGestureGeometry geometry {
        .columns = m_impl->currentFrame->columns,
        .cell_width = drag.cellWidth,
        .padding_left = 0,
        .screen_height = drag.screenHeight,
    };
    const auto event = m_impl->dragEvent.get();
    const std::array<std::pair<GhosttySelectionGestureEventOption, const void*>, 4> options {{
        {GHOSTTY_SELECTION_GESTURE_EVENT_OPT_REF, &*cell},
        {GHOSTTY_SELECTION_GESTURE_EVENT_OPT_POSITION, &position},
        {GHOSTTY_SELECTION_GESTURE_EVENT_OPT_GEOMETRY, &geometry},
        {GHOSTTY_SELECTION_GESTURE_EVENT_OPT_RECTANGLE, &drag.rectangle},
    }};
    auto result = GHOSTTY_SUCCESS;
    for (const auto& [option, value] : options) {
        if (result == GHOSTTY_SUCCESS) {
            result = ghostty_selection_gesture_event_set(event, option, value);
        }
    }
    if (result != GHOSTTY_SUCCESS) {
        return ghosttyFailed(u"selection drag", result);
    }
    return m_impl->applyGesture(event);
}

void GhosttyTerminalKernel::releaseSelection()
{
    std::scoped_lock lock(m_impl->mutex);
    if (!std::exchange(m_impl->pressing, false)) {
        return;
    }
    (void)ghostty_selection_gesture_event(
        m_impl->gesture, m_impl->terminal.get(), m_impl->releaseEvent.get(), nullptr);
}

GhosttyTerminalKernel::Result GhosttyTerminalKernel::clearSelection()
{
    std::scoped_lock lock(m_impl->mutex);
    if (!m_impl->ready())
        return needsCheckpoint(u"Terminal selection");
    if (const auto result = m_impl->installSelection(nullptr); result != GHOSTTY_SUCCESS) {
        return ghosttyFailed(u"selection clear", result);
    }
    m_impl->pressing = false;
    return m_impl->repaint();
}

GhosttyTerminalKernel::Result GhosttyTerminalKernel::refreshFrame()
{
    std::scoped_lock lock(m_impl->mutex);
    if (!m_impl->ready())
        return needsCheckpoint(u"Terminal refresh");
    if (m_impl->holdUntil) {
        if (auto released = m_impl->releaseExpiredRenderHold(); !released)
            return std::unexpected(std::move(released.error()));
        if (m_impl->holdUntil)
            return m_impl->currentFrame;
        ++m_impl->viewportRevision;
    }
    return m_impl->repaint();
}

std::expected<QString, Failure> GhosttyTerminalKernel::selectedText()
{
    std::scoped_lock lock(m_impl->mutex);
    if (!m_impl->ready())
        return needsCheckpoint(u"Terminal selection");
    GhosttySelection selection {};
    auto result = ghostty_terminal_get(
        m_impl->terminal.get(),
        GHOSTTY_TERMINAL_DATA_SELECTION,
        &selection);
    if (result == GHOSTTY_NO_VALUE) {
        return QString {};
    }
    if (result != GHOSTTY_SUCCESS) {
        return ghosttyFailed(u"selection", result);
    }
    FormatterHandle formatter;
    result = ghostty_formatter_terminal_new(nullptr, std::out_ptr(formatter), m_impl->terminal.get());
    const bool unwrap = true;
    if (result == GHOSTTY_SUCCESS) {
        result = ghostty_formatter_set(formatter.get(), GHOSTTY_FORMATTER_OPT_UNWRAP, &unwrap);
    }
    if (result == GHOSTTY_SUCCESS) {
        result = ghostty_formatter_set(formatter.get(), GHOSTTY_FORMATTER_OPT_SELECTION, &selection);
    }
    if (result != GHOSTTY_SUCCESS) {
        return ghosttyFailed(u"selection formatter", result);
    }
    const auto text = bytesOf(u"selection copy", KODOSI_MAX_FRAME_BYTES, ghostty_formatter_format_buf, formatter.get());
    if (!text) {
        return std::unexpected(text.error());
    }
    return QString::fromUtf8(*text);
}

GhosttyTerminalKernel::Result GhosttyTerminalKernel::configure(const TerminalKernelSettings& settings)
{
    std::scoped_lock lock(m_impl->mutex);
    const auto previous = std::exchange(m_impl->settings, settings);
    if (settings == previous || !m_impl->ready()) {
        return m_impl->currentFrame;
    }
    if (auto configured = applySettings(m_impl->terminal.get(), settings); !configured) {
        m_impl->failed = true;
        return std::unexpected(std::move(configured.error()));
    }
    if (settings.scrollbackLines != previous.scrollbackLines) {
        if (const auto result = m_impl->refreshSelection(); result != GHOSTTY_SUCCESS) {
            return m_impl->broken(u"selection refresh", result);
        }
        ++m_impl->viewportRevision;
    }
    return m_impl->repaint();
}

std::optional<std::uint64_t> GhosttyTerminalKernel::nextSequence() const
{
    std::scoped_lock lock(m_impl->mutex);
    return m_impl->terminal != nullptr ? std::optional {m_impl->nextSequence} : std::nullopt;
}

bool GhosttyTerminalKernel::compressHistory()
{
    std::scoped_lock lock(m_impl->mutex);
    if (!m_impl->ready()) {
        return false;
    }
    auto progress = GHOSTTY_TERMINAL_COMPRESSION_RESULT_COMPLETE;
    const auto result = ghostty_terminal_compress(
        m_impl->terminal.get(),
        GHOSTTY_TERMINAL_COMPRESSION_MODE_INCREMENTAL,
        &progress);
    return result == GHOSTTY_SUCCESS && progress == GHOSTTY_TERMINAL_COMPRESSION_RESULT_PENDING;
}

}
