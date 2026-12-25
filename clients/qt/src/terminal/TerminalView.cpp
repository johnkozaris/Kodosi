#include "terminal/TerminalView.hpp"

#include "presentation/agents/AgentPictures.hpp"

#include <kodosi_runtime.h>

#include <QAccessible>
#include <QFocusEvent>
#include <QFontDatabase>
#include <QGuiApplication>
#include <QQuickWindow>
#include <QtQuick/private/qquickaccessibleattached_p.h>

#include <algorithm>
#include <array>
#include <chrono>
#include <cmath>
#include <limits>

using namespace Qt::StringLiterals;

namespace kodosi {
namespace {

constexpr std::chrono::seconds historyCompressionIdle { 2 };
constexpr std::chrono::milliseconds minimumFrameInterval { 8 };

QFont terminalFont(const TerminalSettings& settings)
{
    QStringList families { settings.fontFamily };
#ifdef Q_OS_WIN
    if (settings.fontFamily == "monospace"_L1)
        families = { u"Cascadia Mono"_s, u"Consolas"_s };
#endif
    // It has the symbols that prompts draw.
    families.append(u"Kodosi NF Mono"_s);
    QFont font(QFontDatabase::systemFont(QFontDatabase::FixedFont));
    font.setFamilies(families);
    font.setFixedPitch(true);
    font.setStyleHint(QFont::Monospace);
    font.setPixelSize(settings.fontSize);
    return font;
}

}

TerminalView::TerminalView(QQuickItem* parent)
    : QQuickItem(parent)
    , m_font(terminalFont(m_settings))
{
    setFlags(flags() | ItemHasContents | ItemAcceptsInputMethod | ItemAcceptsDrops);
    setClip(true);
    setActiveFocusOnTab(true);
    setAcceptedMouseButtons(Qt::AllButtons);
    setAcceptHoverEvents(true);
    // The item is part of what a screen reader finds. TerminalAccessible tells what it is.
    qmlAttachedPropertiesObject<QQuickAccessibleAttached>(this, true);
    m_historyCompressionTimer.setSingleShot(true);
    connect(&m_historyCompressionTimer, &QTimer::timeout, this, [this] {
        if (m_terminal && m_terminal->feed->kernel.compressHistory())
            m_historyCompressionTimer.start(0);
    });
    m_refreshTimer.setSingleShot(true);
    m_refreshTimer.setTimerType(Qt::PreciseTimer);
    connect(&m_refreshTimer, &QTimer::timeout, this, [this] {
        if (m_terminal)
            show(m_terminal->feed->kernel.refreshFrame());
    });
    m_cursorBlinkTimer.setInterval(500);
    connect(&m_cursorBlinkTimer, &QTimer::timeout, this, [this] {
        m_cursorPhaseVisible = !m_cursorPhaseVisible;
        update();
    });
    m_catchUp.setSingleShot(true);
    connect(&m_catchUp, &QTimer::timeout, this, [this] {
        if (!m_terminal)
            return;
        tellFocus(m_terminal->returning);
        tellSize();
    });
    connect(this, &QQuickItem::enabledChanged, this, &TerminalView::synchronizeInteraction);
    connect(this, &QQuickItem::opacityChanged, this, &TerminalView::synchronizeInteraction);
    followWindow(window());
}

TerminalView::~TerminalView()
{
    detach();
    removePictureFiles(QStringList(m_pictures.cbegin(), m_pictures.cend()));
}

QSizeF TerminalView::gridSize() const
{
    return m_frame ? TerminalRasterizer::logicalSize(*m_frame, m_font, m_settings.lineHeight, devicePixelRatio()) : QSizeF {};
}

qreal TerminalView::devicePixelRatio() const
{
    return window() ? window()->effectiveDevicePixelRatio() : 1;
}

QSizeF TerminalView::terminalCellSize() const
{
    return TerminalRasterizer::cellSize(m_font, m_settings.lineHeight, devicePixelRatio());
}

TerminalView::ViewGrid TerminalView::gridOfView(QSizeF view, QSizeF cell, qreal devicePixelRatio)
{
    const auto count = [](qreal length, qreal size) {
        return static_cast<std::uint16_t>(std::clamp(std::floor(length / size), 1.0, qreal(std::numeric_limits<std::uint16_t>::max())));
    };
    const auto pixels = [&](qreal size) { return static_cast<std::uint32_t>(std::max(1LL, std::llround(size * devicePixelRatio))); };
    return { .columns = count(view.width(), cell.width()), .rows = count(view.height(), cell.height()),
        .cellWidthPixels = pixels(cell.width()), .cellHeightPixels = pixels(cell.height()) };
}

QJsonObject TerminalView::startSize(QSizeF view, const TerminalSettings& settings, qreal devicePixelRatio)
{
    const auto cell = TerminalRasterizer::cellSize(terminalFont(settings), settings.lineHeight, devicePixelRatio);
    if (view.isEmpty() || cell.isEmpty())
        return {};
    const auto grid = gridOfView(view, cell, devicePixelRatio);
    return { { u"cols"_s, grid.columns }, { u"rows"_s, grid.rows }, { u"cellWidthPixels"_s, qint64 { grid.cellWidthPixels } },
        { u"cellHeightPixels"_s, qint64 { grid.cellHeightPixels } } };
}

qreal TerminalView::viewportScale() const
{
    const auto grid = gridSize();
    return grid.isEmpty() || size().isEmpty() ? 1 : std::min({ 1.0, width() / grid.width(), height() / grid.height() });
}

QRectF TerminalView::cellRect(int column, int row, int width) const
{
    const auto cell = terminalCellSize() * viewportScale();
    return { cell.width() * column, cell.height() * row, cell.width() * width, cell.height() };
}

QPointF TerminalView::gridPoint(const QPointF& point) const
{
    return point / viewportScale();
}

bool TerminalView::hasSelection() const
{
    return m_frame
        && std::ranges::any_of(m_frame->lines, [](const auto& line) { return std::ranges::any_of(line->cells, &TerminalCell::selected); });
}

void TerminalView::setSettings(const TerminalSettings& settings)
{
    const auto before = std::exchange(m_settings, settings.bounded());
    if (before == m_settings)
        return;
    const auto font = std::exchange(m_font, terminalFont(m_settings));
    if (font != m_font || before.lineHeight != m_settings.lineHeight)
        invalidateMetrics();
    configureKernel();
    emit settingsChanged();
}

void TerminalView::setDark(bool dark)
{
    const auto look = dark ? TerminalLook::Dark : TerminalLook::Light;
    if (std::exchange(m_look, look) == look)
        return;
    m_palette = TerminalRasterizer::palette(look);
    update();
    configureKernel();
    emit darkChanged();
}

TerminalKernelSettings TerminalView::kernelSettings() const
{
    constexpr std::array styles { TerminalCursorStyle::Block, TerminalCursorStyle::Bar, TerminalCursorStyle::Underline };
    return { .cursorStyle = styles[static_cast<std::size_t>(m_settings.cursor)], .cursorBlink = m_settings.blink,
        .scrollbackLines = static_cast<std::size_t>(m_settings.scrollback), .look = m_look };
}

void TerminalView::configureKernel()
{
    if (m_terminal)
        show(m_terminal->feed->kernel.configure(kernelSettings()));
}

void TerminalView::setCanType(bool canType)
{
    if (std::exchange(m_canType, canType) == canType)
        return;
    if (!canType) {
        endInteraction();
        m_clipboardRead.reset();
    }
    showTerminalPointer();
    tellFocus(!m_focusMovedHere);
    catchUpLater();
    if (QAccessible::isActive()) {
        QAccessible::State changed;
        changed.readOnly = true;
        changed.editable = true;
        QAccessibleStateChangeEvent event(this, changed);
        QAccessible::updateAccessibility(&event);
    }
    update();
    emit canTypeChanged();
}

CommandSink::Sent TerminalView::attach(TerminalChannel& runtime, const QString& sessionId, const QString& incarnationId)
{
    detach();
    auto feed = std::make_shared<TerminalFeed>(
        kernelSettings(), [this] { QMetaObject::invokeMethod(this, &TerminalView::takeNews, Qt::QueuedConnection); });
    if (const auto connected = runtime.connectTerminal(sessionId, feed); !connected)
        return connected;
    m_terminal = std::make_shared<Attachment>(runtime, sessionId, incarnationId, std::move(feed));
    catchUpLater();
    return {};
}

void TerminalView::detach()
{
    const auto terminal = std::exchange(m_terminal, nullptr);
    if (!terminal)
        return;
    terminal->feed->leave();
    terminal->runtime.disconnectTerminal(terminal->feed->view);
    m_catchUp.stop();
    m_wheelRest = 0;
    m_clipboardRead.reset();
    endInteraction();
    present({});
    forgetRaster();
}

void TerminalView::takeNews()
{
    const auto terminal = m_terminal;
    if (!terminal)
        return;
    const auto news = terminal->feed->take(!m_frame || onScreen());
    if (news.failure)
        return fallBehind(*news.failure);
    if (news.frame)
        show(news.frame);
    if (news.output && !show(terminal->feed->kernel.latestFrame()))
        return;
    applyClipboard(news.clipboard);
    if (!news.refusedSize.isEmpty() && news.refusedSize == terminal->sizeRequest)
        terminal->grid.reset();
    if (news.connected)
        emit connectionCompleted(*news.connected);
    if (m_terminal != terminal)
        return;
    if (news.connected == KODOSI_FFI_OK) {
        tellFocus(!m_focusMovedHere);
        catchUpLater();
    }
    if (news.closed) {
        detach();
        emit terminalClosed(*news.closed);
    }
}

bool TerminalView::show(const GhosttyTerminalKernel::Result& made)
{
    using Code = GhosttyTerminalKernel::Failure::Code;
    if (made) {
        // Another thread can have been slower with an older one.
        if (*made && (!m_frame || (*made)->displayRevision > m_frame->displayRevision))
            present(*made);
        return true;
    }
    if (made.error().code != Code::StaleFrame)
        fallBehind(made.error().message);
    return false;
}

void TerminalView::present(GhosttyTerminalKernel::Frame frame)
{
    const bool looksSame = m_frame && frame && frame->looksLike(*m_frame);
    const auto textBefore = !looksSame && QAccessible::isActive() ? accessibleText() : QString {};
    const bool readyChanged = terminalReady() != (frame != nullptr);
    m_frame = std::move(frame);
    m_pressedLink.reset();
    if (m_frame) {
        m_historyCompressionTimer.start(historyCompressionIdle);
        const auto grid = gridSize();
        setImplicitSize(grid.width(), grid.height());
        catchUpLater();
    } else {
        m_historyCompressionTimer.stop();
    }
    if (m_frame && m_frame->refreshAt) {
        const auto wait = std::chrono::ceil<std::chrono::milliseconds>(*m_frame->refreshAt - std::chrono::steady_clock::now());
        m_refreshTimer.start(std::max(minimumFrameInterval, wait));
    } else {
        m_refreshTimer.stop();
    }
    showTerminalPointer();
    if (looksSame)
        return;
    updateBlinkTimer();
    update();
    QGuiApplication::inputMethod()->update(readyChanged ? Qt::ImEnabled | Qt::ImCursorRectangle : Qt::ImCursorRectangle);
    emit frameChanged();
    if (readyChanged)
        emit terminalReadyChanged();
    if (QAccessible::isActive())
        announce(textBefore, readyChanged);
}

// The reason is for the log. The person can ask for the terminal again.
void TerminalView::fallBehind(const QString& why)
{
    qWarning().noquote() << "A view lets its terminal go:" << why;
    detach();
    emit terminalClosed(CommandSink::words(KODOSI_FFI_TERMINAL_CHECKPOINT_REJECTED));
}

void TerminalView::refuse(const GhosttyTerminalKernel::Failure& failure)
{
    qWarning().noquote() << "A terminal did not take the input:" << failure.message;
    emit operationError(CommandSink::words(KODOSI_FFI_DESER_FAILED));
}

void TerminalView::geometryChange(const QRectF& newGeometry, const QRectF& oldGeometry)
{
    QQuickItem::geometryChange(newGeometry, oldGeometry);
    update();
    catchUpLater();
}

void TerminalView::itemChange(ItemChange change, const ItemChangeData& value)
{
    QQuickItem::itemChange(change, value);
    if (change == ItemDevicePixelRatioHasChanged)
        invalidateMetrics();
    if (change == ItemSceneChange)
        followWindow(value.window);
    if (change == ItemSceneChange || change == ItemVisibleHasChanged)
        synchronizeInteraction();
}

void TerminalView::invalidateMetrics()
{
    const auto grid = gridSize();
    setImplicitSize(grid.width(), grid.height());
    update();
    catchUpLater();
    QGuiApplication::inputMethod()->update(Qt::ImFont | Qt::ImCursorRectangle);
}

void TerminalView::followWindow(QQuickWindow* window)
{
    disconnect(m_windowVisibilityConnection);
    if (window)
        m_windowVisibilityConnection = connect(window, &QWindow::visibilityChanged, this, &TerminalView::synchronizeInteraction);
}

bool TerminalView::onScreen() const
{
    return isVisible() && (!window() || (window()->isVisible() && window()->visibility() != QWindow::Minimized));
}

bool TerminalView::interactionAvailable() const
{
    return window() && onScreen() && isEnabled() && opacity() > 0;
}

void TerminalView::synchronizeInteraction()
{
    takeNews();
    if (!interactionAvailable())
        endInteraction();
    updateBlinkTimer();
    tellFocus();
    catchUpLater();
    QGuiApplication::inputMethod()->update(Qt::ImEnabled | Qt::ImCursorRectangle);
    update();
}

void TerminalView::endInteraction()
{
    ++m_inputGeneration;
    m_takenKeys.clear();
    m_pressedLink.reset();
    m_selecting = false;
    m_reportedMouseButton = Qt::NoButton;
    dropComposition();
}

void TerminalView::dropComposition()
{
    auto* inputMethod = QGuiApplication::inputMethod();
    if (!std::exchange(m_preedit, {}).isEmpty() && hasActiveFocus())
        inputMethod->reset();
    inputMethod->update(Qt::ImEnabled | Qt::ImCursorRectangle);
}

void TerminalView::pick(Qt::FocusReason reason)
{
    forceActiveFocus(reason);
    if (!m_terminal) {
        m_focusMovedHere = hasActiveFocus();
    } else if (std::exchange(m_terminal->returning, false)) {
        m_terminal->focused = false;
        tellFocus();
    }
}

void TerminalView::focusInEvent(QFocusEvent* event)
{
    QQuickItem::focusInEvent(event);
    // A menu or a dialog that closes gives the keyboard back.
    const auto reason = event->reason();
    m_focusMovedHere = reason != Qt::PopupFocusReason && reason != Qt::OtherFocusReason;
    tellFocus(!m_focusMovedHere);
    updateBlinkTimer();
    if (reason != Qt::ActiveWindowFocusReason)
        emit focused();
}

void TerminalView::focusOutEvent(QFocusEvent* event)
{
    m_focusMovedHere = false;
    tellFocus();
    m_takenKeys.clear();
    m_preedit.clear();
    updateBlinkTimer();
    update();
    QQuickItem::focusOutEvent(event);
}

bool TerminalView::blinks() const
{
    return m_frame && m_frame->cursor.blinking && m_frame->cursor.visible && hasActiveFocus() && interactionAvailable();
}

void TerminalView::updateBlinkTimer()
{
    if (blinks() && m_cursorBlinkTimer.isActive())
        return;
    if (blinks())
        m_cursorBlinkTimer.start();
    else
        m_cursorBlinkTimer.stop();
    if (!std::exchange(m_cursorPhaseVisible, true))
        update();
}

void TerminalView::catchUpLater()
{
    if (m_terminal && !m_catchUp.isActive())
        m_catchUp.start(0);
}

/// The person is at this terminal, or no longer. The one that they use last decides its size on every device.
void TerminalView::tellFocus(bool returning)
{
    if (!m_terminal)
        return;
    const bool focused = hasActiveFocus() && m_canType && interactionAvailable();
    if (focused == m_terminal->focused)
        return;
    m_terminal->returning = focused && returning;
    const auto fields = m_terminal->returning ? QJsonObject { { u"returning"_s, true } } : QJsonObject {};
    if (tell(focused ? "session.focus"_L1 : "session.blur"_L1, fields)) {
        m_terminal->focused = focused;
        m_focusMovedHere = false;
    }
}

void TerminalView::tellSize()
{
    const auto cell = terminalCellSize();
    if (!m_frame || !m_canType || !interactionAvailable() || size().isEmpty() || cell.isEmpty())
        return;
    const auto grid = gridOfView(size(), cell, devicePixelRatio());
    if (m_terminal->grid == grid)
        return;
    const auto request = CommandSink::newId();
    const QJsonObject fields { { u"requestId"_s, request }, { u"cols"_s, grid.columns }, { u"rows"_s, grid.rows },
        { u"cellWidthPixels"_s, qint64 { grid.cellWidthPixels } }, { u"cellHeightPixels"_s, qint64 { grid.cellHeightPixels } } };
    if (tell("session.resize"_L1, fields)) {
        m_terminal->grid = grid;
        m_terminal->sizeRequest = request;
    }
}

bool TerminalView::tell(QLatin1StringView command, QJsonObject fields)
{
    fields.insert("sessionId"_L1, m_terminal->sessionId);
    fields.insert("expectedRuntimeIncarnationId"_L1, m_terminal->incarnationId);
    fields.insert("view"_L1, static_cast<qint64>(m_terminal->feed->view));
    return m_terminal->runtime.send(command, std::move(fields)).has_value();
}

}
