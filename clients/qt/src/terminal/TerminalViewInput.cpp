#include "terminal/TerminalView.hpp"
#include "presentation/AgentPictures.hpp"
#include "presentation/Link.hpp"
#include "terminal/TerminalLink.hpp"

#include <kodosi_runtime.h>

#include <QClipboard>
#include <QCoreApplication>
#include <QCursor>
#include <QDesktopServices>
#include <QDir>
#include <QDropEvent>
#include <QGuiApplication>
#include <QHoverEvent>
#include <QInputMethodEvent>
#include <QKeyEvent>
#include <QKeySequence>
#include <QMimeData>
#include <QMouseEvent>
#include <QPointer>
#include <QQuickWindow>
#include <QSet>
#include <QStyleHints>
#include <QThreadPool>
#include <QTimer>
#include <QWheelEvent>

#include <algorithm>
#include <cmath>
#include <limits>

namespace kodosi {
namespace {

constexpr qsizetype maximumQueuedInputBytes = 1024 * 1024;
constexpr std::size_t maximumQueuedInputFrames = 1024;
constexpr int maximumWheelRowsPerEvent = 100;
constexpr int wheelNotchAngle = 120;
constexpr int rowsPerWheelNotch = 3;
constexpr int wheelRowAngle = wheelNotchAngle / rowsPerWheelNotch;

TerminalMouseButton mouseButton(const Qt::MouseButton button)
{
    switch (button) {
    case Qt::LeftButton:
        return TerminalMouseButton::Left;
    case Qt::RightButton:
        return TerminalMouseButton::Right;
    case Qt::MiddleButton:
        return TerminalMouseButton::Middle;
    default:
        return TerminalMouseButton::None;
    }
}

std::optional<TerminalScroll> historyScroll(const QKeyEvent& event, const int page)
{
    using enum TerminalScroll::By;
    if (event.modifiers() == Qt::ShiftModifier) {
        switch (event.key()) {
        case Qt::Key_PageUp:
            return TerminalScroll {Rows, -page};
        case Qt::Key_PageDown:
            return TerminalScroll {Rows, page};
        case Qt::Key_Home:
            return TerminalScroll {ToTop};
        case Qt::Key_End:
            return TerminalScroll {ToBottom};
        }
    } else if (event.modifiers() == (Qt::ControlModifier | Qt::ShiftModifier)) {
        switch (event.key()) {
        case Qt::Key_Up:
            return TerminalScroll {Prompts, -1};
        case Qt::Key_Down:
            return TerminalScroll {Prompts, 1};
        }
    }
    return std::nullopt;
}

QSet<int>& appKeys()
{
    static QSet<int> keys;
    return keys;
}

bool isPasteShortcut(const QKeyEvent* event)
{
    const auto modifiers = event->modifiers();
    const auto terminalShortcut = event->key() == Qt::Key_V
        && modifiers == (Qt::ControlModifier | Qt::ShiftModifier);
    const auto platformShortcut = event->matches(QKeySequence::Paste)
        && !modifiers.testFlag(Qt::ControlModifier);
    return terminalShortcut || platformShortcut;
}

QClipboard::Mode selectionOrClipboard()
{
    const auto* clipboard = QGuiApplication::clipboard();
    return clipboard != nullptr && clipboard->supportsSelection() ? QClipboard::Selection : QClipboard::Clipboard;
}

QStringList localFiles(const QMimeData& mime)
{
    QStringList files;
    for (const auto& url : mime.urls()) {
        if (url.isLocalFile())
            files.append(QDir::toNativeSeparators(url.toLocalFile()));
    }
    return files;
}

}

void TerminalView::setAppKeys(const QList<QKeySequence>& keys)
{
    appKeys().clear();
    for (const auto& key : keys) {
        appKeys().insert(key[0].toCombined());
    }
}

bool TerminalView::event(QEvent* event)
{
    if (event->type() == QEvent::ShortcutOverride && hasActiveFocus() && interactionAvailable()) {
        const auto* key = static_cast<QKeyEvent*>(event);
        const auto modifiers = key->modifiers();
        if ((modifiers == Qt::ControlModifier
                || modifiers == Qt::AltModifier
                || modifiers == Qt::NoModifier)
            && !appKeys().contains(key->keyCombination().toCombined())) {
            event->accept();
            return true;
        }
    }
    return QQuickItem::event(event);
}

void TerminalView::keyPressEvent(QKeyEvent* event)
{
    refreshHoverLink(event);
    if (!interactionAvailable() || !terminalReady()) {
        QQuickItem::keyPressEvent(event);
        return;
    }
    if (event->key() == Qt::Key_C
        && event->modifiers().testFlags(Qt::ControlModifier | Qt::ShiftModifier)
        && copySelection()) {
        m_takenKeys.insert(event->key());
        event->accept();
        return;
    }
    if (const auto scroll = historyScroll(*event, m_frame->rows)) {
        m_takenKeys.insert(event->key());
        show(m_kernel->scroll(*scroll));
        event->accept();
        return;
    }
    if (isPasteShortcut(event)) {
        m_takenKeys.insert(event->key());
        if (m_canSendInput && !event->isAutoRepeat()) {
            pasteClipboard(event->key() == Qt::Key_Insert ? selectionOrClipboard() : QClipboard::Clipboard);
        }
        event->accept();
        return;
    }
    if (!m_canSendInput) {
        QQuickItem::keyPressEvent(event);
        return;
    }
    auto text = event->text();
    if (text.size() == 1 && text.front().isHighSurrogate()) {
        m_highSurrogate = text.front();
        event->accept();
        return;
    }
    if (!m_highSurrogate.isNull()) {
        if (text.size() == 1 && text.front().isLowSurrogate()) {
            text.prepend(m_highSurrogate);
        }
        m_highSurrogate = QChar {};
    }
    if (sendKey(
            event,
            event->isAutoRepeat() ? TerminalKeyAction::Repeat : TerminalKeyAction::Press)) {
        event->accept();
        return;
    }
    const auto typed = std::ranges::none_of(text, [](const QChar character) {
        return character.category() == QChar::Other_Control;
    });
    if (!text.isEmpty() && typed
        && !event->modifiers().testAnyFlags(
            Qt::ControlModifier | Qt::AltModifier | Qt::MetaModifier)
        && event->key() != Qt::Key_Return
        && event->key() != Qt::Key_Enter
        && event->key() != Qt::Key_Tab
        && event->key() != Qt::Key_Backtab) {
        sendText(text);
        event->accept();
        return;
    }
    QQuickItem::keyPressEvent(event);
}

void TerminalView::keyReleaseEvent(QKeyEvent* event)
{
    refreshHoverLink(event);
    if (m_takenKeys.contains(event->key())) {
        if (!event->isAutoRepeat()) {
            m_takenKeys.remove(event->key());
        }
        event->accept();
        return;
    }
    if (event->isAutoRepeat()) {
        event->accept();
        return;
    }
    if (!takesInput()) {
        QQuickItem::keyReleaseEvent(event);
        return;
    }
    if (sendKey(event, TerminalKeyAction::Release)) {
        event->accept();
        return;
    }
    QQuickItem::keyReleaseEvent(event);
}

void TerminalView::inputMethodEvent(QInputMethodEvent* event)
{
    if (!takesInput()) {
        QQuickItem::inputMethodEvent(event);
        return;
    }
    if (!event->commitString().isEmpty()) {
        sendText(event->commitString());
    }
    if (m_preedit != event->preeditString()) {
        m_preedit = event->preeditString();
        update();
    }
    event->accept();
}

QVariant TerminalView::inputMethodQuery(const Qt::InputMethodQuery query) const
{
    switch (query) {
    case Qt::ImEnabled:
        return takesInput();
    case Qt::ImFont:
        return m_font;
    case Qt::ImCursorRectangle:
        if (m_frame)
            return cellRect(m_frame->cursor.column, m_frame->cursor.row);
        return QRectF {};
    case Qt::ImCursorPosition:
    case Qt::ImAnchorPosition:
        return 0;
    case Qt::ImSurroundingText:
    case Qt::ImCurrentSelection:
        return QString {};
    default:
        return QQuickItem::inputMethodQuery(query);
    }
}

void TerminalView::mousePressEvent(QMouseEvent* event)
{
    m_pressedAt = event->timestamp();
    if (!interactionAvailable() || !terminalReady()) {
        QQuickItem::mousePressEvent(event);
        return;
    }
    forceActiveFocus(Qt::MouseFocusReason);
    if (m_canSendInput
        && sendMouseEvent(
            TerminalMouseAction::Press,
            mouseButton(event->button()),
            event->position(),
            event->modifiers(),
            event->buttons() != Qt::NoButton)) {
        m_reportedMouseButton = event->button();
        m_pressedLink.reset();
        m_selecting = false;
        event->accept();
        return;
    }
    if (event->button() == Qt::RightButton) {
        emit contextMenuRequested(
            event->position().x(),
            event->position().y());
        event->accept();
        return;
    }
    if (event->button() == Qt::MiddleButton && selectionOrClipboard() == QClipboard::Selection) {
        pasteClipboard(QClipboard::Selection);
        event->accept();
        return;
    }
    if (event->button() != Qt::LeftButton) {
        QQuickItem::mousePressEvent(event);
        return;
    }
    const auto cell = terminalCellAt(event->position());
    if (!cell) {
        QQuickItem::mousePressEvent(event);
        return;
    }
    if (opensLinks(event->modifiers())) {
        if (auto link = linkAtCell(*cell)) {
            m_pressedLink = std::move(*link);
            m_selecting = false;
            event->accept();
            return;
        }
    }
    m_pressedLink.reset();
    pressSelection(event, *cell);
    event->accept();
}

void TerminalView::mouseDoubleClickEvent(QMouseEvent* event)
{
    if (event->timestamp() == m_pressedAt) {
        event->accept();
        return;
    }
    mousePressEvent(event);
}

void TerminalView::mouseMoveEvent(QMouseEvent* event)
{
    if (m_canSendInput
        && m_reportedMouseButton != Qt::NoButton
        && sendMouseEvent(
            TerminalMouseAction::Motion,
            mouseButton(m_reportedMouseButton),
            event->position(),
            event->modifiers(),
            event->buttons() != Qt::NoButton)) {
        event->accept();
        return;
    }
    if (m_pressedLink && event->buttons().testFlag(Qt::LeftButton)) {
        event->accept();
        return;
    }
    if (!m_selecting || !event->buttons().testFlag(Qt::LeftButton)) {
        QQuickItem::mouseMoveEvent(event);
        return;
    }
    dragSelection(event->position(), event->modifiers());
    event->accept();
}

void TerminalView::mouseReleaseEvent(QMouseEvent* event)
{
    if (event->button() == m_reportedMouseButton) {
        (void)sendMouseEvent(
            TerminalMouseAction::Release,
            mouseButton(event->button()),
            event->position(),
            event->modifiers(),
            false);
        m_reportedMouseButton = Qt::NoButton;
        event->accept();
        return;
    }
    if (event->button() == Qt::LeftButton && m_pressedLink) {
        const auto pressed = std::exchange(m_pressedLink, std::nullopt);
        const auto cell = terminalCellAt(
            event->position(),
            CellHitTest::Strict);
        const auto released = cell ? linkAtCell(*cell) : std::nullopt;
        if (released && *released == *pressed) {
            activateLink(*released);
        }
        event->accept();
        return;
    }
    if (event->button() != Qt::LeftButton || !m_selecting) {
        QQuickItem::mouseReleaseEvent(event);
        return;
    }
    dragSelection(event->position(), event->modifiers());
    m_kernel->releaseSelection();
    m_selecting = false;
    if (selectionOrClipboard() == QClipboard::Selection) {
        (void)copySelection(QClipboard::Selection);
    }
    event->accept();
}

void TerminalView::hoverMoveEvent(QHoverEvent* event)
{
    m_hoverPosition = event->position();
    (void)sendMouseEvent(
        TerminalMouseAction::Motion,
        TerminalMouseButton::None,
        event->position(),
        event->modifiers(),
        false);
    updateHoverLink(event->position(), event->modifiers());
    event->accept();
}

void TerminalView::hoverLeaveEvent(QHoverEvent* event)
{
    m_hoverPosition.reset();
    showTerminalPointer();
    event->accept();
}

void TerminalView::wheelEvent(QWheelEvent* event)
{
    if (!interactionAvailable() || !terminalReady()
        || (event->pixelDelta().y() == 0 && event->angleDelta().y() == 0)) {
        QQuickItem::wheelEvent(event);
        return;
    }
    event->accept();
    const auto rows = wheelRows(event);
    if (rows == 0)
        return;
    const auto button = rows < 0 ? TerminalMouseButton::WheelUp : TerminalMouseButton::WheelDown;
    const auto report = [&] {
        return m_canSendInput
            && sendMouseEvent(TerminalMouseAction::Press, button, event->position(), event->modifiers(), false);
    };
    if (report()) {
        for (auto row = 1; row < std::abs(rows); ++row)
            (void)report();
        return;
    }
    show(m_kernel->scroll({TerminalScroll::By::Rows, rows}));
}

bool TerminalView::sendMouseEvent(
    const TerminalMouseAction action,
    const TerminalMouseButton button,
    const QPointF& position,
    const Qt::KeyboardModifiers keyboardModifiers,
    const bool anyButtonPressed)
{
    if (!takesInput()) {
        return false;
    }
    if (action != TerminalMouseAction::Release && keyboardModifiers.testFlag(Qt::ShiftModifier)
        && (!m_frame || !m_frame->mouseShiftCapture)) {
        return false;
    }
    const auto cellSize = terminalCellSize();
    if (cellSize.isEmpty() || width() <= 0 || height() <= 0) {
        return false;
    }
    auto point = gridPoint(position);
    const auto grid = gridSize();
    if (action == TerminalMouseAction::Release) {
        // A drag can finish beyond the grid. The program still owns the button it pressed.
        point.setX(std::clamp(point.x(), 0.0, std::max(0.0, grid.width() - 1)));
        point.setY(std::clamp(point.y(), 0.0, std::max(0.0, grid.height() - 1)));
    } else if (point.x() < 0 || point.y() < 0 || point.x() >= grid.width() || point.y() >= grid.height()) {
        return false;
    }
    const auto pixels = [](const qreal size) { return static_cast<std::uint32_t>(std::ceil(size)); };
    auto encoded = m_kernel->encodeMouse({
        .action = action,
        .button = button,
        .modifiers = keyboardModifiers,
        .x = static_cast<float>(point.x()),
        .y = static_cast<float>(point.y()),
        .screenWidth = pixels(grid.width()),
        .screenHeight = pixels(grid.height()),
        .cellWidth = pixels(cellSize.width()),
        .cellHeight = pixels(cellSize.height()),
        .anyButtonPressed = anyButtonPressed,
    });
    if (!encoded) {
        refuse(encoded.error());
        return true;
    }
    if (encoded->isEmpty()) {
        return false;
    }
    (void)enqueueInput(std::move(*encoded));
    return true;
}

void TerminalView::sendText(const QString& text)
{
    (void)enqueueInput(text.toUtf8());
}

auto TerminalView::clipboardTarget()
{
    // An external clipboard can pump events while it supplies a format.
    return [view = QPointer(this), generation = m_inputGeneration] {
        return view && generation == view->m_inputGeneration ? view.data() : nullptr;
    };
}

void TerminalView::pasteClipboard(const QClipboard::Mode mode)
{
    if (!takesInput()) {
        return;
    }
    auto* clipboard = QGuiApplication::clipboard();
    if (clipboard == nullptr) {
        return;
    }
    const auto current = clipboardTarget();
    const QPointer<const QMimeData> mime(clipboard->mimeData(mode));
    if (!current() || !mime)
        return;
    auto files = localFiles(*mime);
    if (!current() || !mime)
        return;
    if (!files.isEmpty()) {
        emit filesPasted(std::move(files));
        return;
    }
    const auto text = mime->text();
    if (!current() || !mime)
        return;
    if (text.isEmpty()) {
        pastePicture(*mime);
        return;
    }
    if (!roomForInput(text.size()))
        return;
    auto bytes = text.toUtf8();
    if (!roomForInput(bytes.size()))
        return;
    auto encoded = m_kernel->encodePaste(std::move(bytes));
    if (!encoded) {
        refuse(encoded.error());
        return;
    }
    (void)enqueueInput(std::move(*encoded));
}

void TerminalView::pastePicture(const QMimeData& mime)
{
    const auto target = clipboardTarget();
    auto source = pictureIn(mime);
    if (!source || !target()) {
        return;
    }
    QThreadPool::globalInstance()->start([target, source = std::move(source), file = agentPictureFile()] {
        const auto picture = source();
        const auto ready = picture != nullptr && readyPicture(*picture, file).has_value();
        QMetaObject::invokeMethod(QCoreApplication::instance(), [target, ready, file] {
            auto* view = target();
            const auto current = view && view->takesInput();
            if (!current || !ready) {
                removePictureFiles({ file });
                if (current)
                    emit view->operationError(unreadablePicture());
                return;
            }
            view->m_pictures.push_back(file);
            if (view->m_pictures.size() > 4) {
                removePictureFiles({ view->m_pictures.front() });
                view->m_pictures.pop_front();
            }
            emit view->picturePasted(file);
        });
    });
}

bool TerminalView::takesFiles(const QDropEvent& event) const
{
    return takesInput() && event.possibleActions().testFlag(Qt::CopyAction) && event.mimeData() != nullptr
        && !localFiles(*event.mimeData()).isEmpty();
}

void TerminalView::dragEnterEvent(QDragEnterEvent* event)
{
    dragMoveEvent(event);
}

void TerminalView::dragMoveEvent(QDragMoveEvent* event)
{
    if (!takesFiles(*event)) {
        event->ignore();
        return;
    }
    event->setDropAction(Qt::CopyAction);
    event->accept();
}

void TerminalView::dropEvent(QDropEvent* event)
{
    if (!takesFiles(*event)) {
        event->ignore();
        return;
    }
    event->setDropAction(Qt::CopyAction);
    event->accept();
    emit filesPasted(localFiles(*event->mimeData()));
}

void TerminalView::applyClipboard(const TerminalClipboardOperations& operations)
{
    auto* clipboard = QGuiApplication::clipboard();
    if (clipboard == nullptr) {
        return;
    }
    const auto current = clipboardTarget();
    bool asks = false;
    for (const auto& operation : operations) {
        if (!current())
            return;
        const auto mode = operation.selection && clipboard->supportsSelection()
            ? QClipboard::Selection
            : QClipboard::Clipboard;
        if (operation.write) {
            if (operation.write->isEmpty()) {
                clipboard->clear(mode);
            } else {
                clipboard->setText(*operation.write, mode);
            }
        } else if (!m_clipboardRead && hasActiveFocus() && interactionAvailable()
                   && m_canSendInput && window()->isActive()) {
            m_clipboardRead = operation;
            if (m_asksBeforeClipboardRead) {
                asks = true;
            } else {
                answerClipboardRead(true);
            }
        }
    }
    if (asks && current()) {
        emit clipboardReadRequested();
    }
}

bool TerminalView::sendKey(QKeyEvent* event, const TerminalKeyAction action)
{
    const auto key = terminalKey(*event);
    if (!key || !takesInput()) {
        return false;
    }
    auto text = event->text();
    if (key->character == 0) {
        text.clear();
    } else if (!text.isEmpty() && (text.size() != 1 || text.front() < u' ' || text.front() == u'\x7f')) {
        const QChar character(static_cast<char16_t>(key->character));
        text = event->modifiers().testFlag(Qt::ShiftModifier) ? character.toUpper() : character;
    }
    auto encoded = m_kernel->encodeKey({
        .key = *key,
        .action = action,
        .text = std::move(text),
        .modifiers = event->modifiers(),
    });
    if (!encoded) {
        refuse(encoded.error());
        return true;
    }
    (void)enqueueInput(std::move(*encoded));
    return true;
}

bool TerminalView::roomForInput(qsizetype bytes)
{
    if (bytes <= maximumQueuedInputBytes - m_queuedInputBytes && m_inputQueue.size() < maximumQueuedInputFrames)
        return true;
    emit operationError(tr("The terminal input queue is full, so Kodosi did not take the input."));
    return false;
}

bool TerminalView::enqueueInput(QByteArray bytes)
{
    if (!takesInput() || bytes.isEmpty() || !roomForInput(bytes.size())
        || !show(m_kernel->scroll({TerminalScroll::By::ToBottom}))) {
        return false;
    }
    m_queuedInputBytes += bytes.size();
    m_inputQueue.push_back(std::move(bytes));
    drainInputQueue();
    return true;
}

void TerminalView::drainInputQueue()
{
    if (m_inputRetryQueued || !takesInput()) {
        return;
    }
    for (int sent = 0; sent < 64 && !m_inputQueue.empty(); ++sent) {
        const auto result = m_runtime->sendTerminalInput(
            m_subscription,
            m_expectedRuntimeIncarnationId,
            m_inputQueue.front());
        if (result) {
            m_queuedInputBytes -= m_inputQueue.front().size();
            m_inputQueue.pop_front();
            m_inputBackoffStep = 0;
            continue;
        }
        if (result.error().ffiResult == KODOSI_FFI_BUSY) {
            const auto milliseconds = inputBackoffMilliseconds[m_inputBackoffStep];
            m_inputBackoffStep = std::min(m_inputBackoffStep + 1, std::size(inputBackoffMilliseconds) - 1);
            drainInputQueueLater(milliseconds);
            return;
        }
        m_inputQueue.clear();
        m_queuedInputBytes = 0;
        m_inputBackoffStep = 0;
        emit operationError(result.error().message);
        return;
    }
    if (!m_inputQueue.empty()) {
        drainInputQueueLater(0);
    }
}

void TerminalView::drainInputQueueLater(const int milliseconds)
{
    m_inputRetryQueued = true;
    later(milliseconds, [this, generation = m_inputGeneration] {
        if (generation == m_inputGeneration) {
            m_inputRetryQueued = false;
            drainInputQueue();
        }
    });
}

std::optional<QPoint> TerminalView::terminalCellAt(
    const QPointF& position,
    const CellHitTest hitTest) const
{
    if (!m_frame || m_frame->columns == 0 || m_frame->rows == 0) {
        return std::nullopt;
    }
    const auto cell = terminalCellSize();
    if (cell.width() <= 0.0 || cell.height() <= 0.0) {
        return std::nullopt;
    }
    const auto point = gridPoint(position);
    if (hitTest == CellHitTest::Strict
        && (position.x() < 0.0 || position.y() < 0.0
            || position.x() >= width() || position.y() >= height()
            || point.x() < 0.0 || point.y() < 0.0
            || point.x() >= cell.width() * m_frame->columns
            || point.y() >= cell.height() * m_frame->rows)) {
        return std::nullopt;
    }
    const auto column = std::clamp(
        static_cast<int>(std::floor(point.x() / cell.width())),
        0,
        static_cast<int>(m_frame->columns) - 1);
    const auto row = std::clamp(
        static_cast<int>(std::floor(point.y() / cell.height())),
        0,
        static_cast<int>(m_frame->rows) - 1);
    return QPoint(column, row);
}

std::optional<QString> TerminalView::linkAtCell(const QPoint& cell)
{
    if (!m_frame) {
        return std::nullopt;
    }
    const auto column = static_cast<std::uint16_t>(cell.x());
    const auto row = static_cast<std::uint16_t>(cell.y());
    if (const auto* shown = m_frame->cell(column, row); shown != nullptr && shown->hyperlink) {
        auto link = m_kernel->linkAt(m_frame->viewportRevision, column, row);
        if (!link) {
            return std::nullopt;
        }
        if (!link->isEmpty()) {
            return *link;
        }
    }
    return terminalTextLinkAt(*m_frame, column, row);
}

bool TerminalView::opensLinks(Qt::KeyboardModifiers modifiers) const
{
    if (!m_canSendInput) {
        return false;
    }
    if (m_frame && m_frame->mouseTracking) {
        if (m_frame->mouseShiftCapture || !modifiers.testFlag(Qt::ShiftModifier)) {
            return false;
        }
        modifiers.setFlag(Qt::ShiftModifier, false);
    }
    return modifiers == Qt::ControlModifier;
}

void TerminalView::activateLink(const QString& link)
{
    const auto decision = decideLink(link, m_otherComputer);
    switch (decision.action) {
    case LinkDecision::Action::Open:
        if (!QDesktopServices::openUrl(decision.url)) {
            emit operationError(tr("Kodosi could not open the link."));
        }
        return;
    case LinkDecision::Action::Ask:
        emit linkQuestionRequested(decision.url, decision.shown);
        return;
    case LinkDecision::Action::Refuse:
        emit linkRefused(decision.shown, decision.reason);
        return;
    }
}

void TerminalView::copyText(const QString& text)
{
    QGuiApplication::clipboard()->setText(text, QClipboard::Clipboard);
}

void TerminalView::updateHoverLink(const QPointF& position, const Qt::KeyboardModifiers modifiers)
{
    const auto cell = opensLinks(modifiers) ? terminalCellAt(position, CellHitTest::Strict) : std::nullopt;
    if (cell && linkAtCell(*cell)) {
        setCursor(Qt::PointingHandCursor);
    } else {
        showTerminalPointer();
    }
}

void TerminalView::refreshHoverLink(const QKeyEvent* event)
{
    const auto modifier = [&]() -> std::optional<Qt::KeyboardModifier> {
        switch (event->key()) {
        case Qt::Key_Shift:
            return Qt::ShiftModifier;
        case Qt::Key_Control:
            return Qt::ControlModifier;
        case Qt::Key_Alt:
            return Qt::AltModifier;
        case Qt::Key_Meta:
            return Qt::MetaModifier;
        default:
            return std::nullopt;
        }
    }();
    if (!modifier || !m_hoverPosition) {
        return;
    }
    auto modifiers = event->modifiers();
    modifiers.setFlag(*modifier, event->type() == QEvent::KeyPress);
    updateHoverLink(*m_hoverPosition, modifiers);
}

void TerminalView::showTerminalPointer()
{
    if (!m_frame) {
        unsetCursor();
    } else if (m_frame->programPointer) {
        setCursor(*m_frame->programPointer);
    } else {
        setCursor(m_frame->mouseTracking && m_canSendInput ? Qt::ArrowCursor : Qt::IBeamCursor);
    }
}

int TerminalView::wheelRows(QWheelEvent* event)
{
    const auto cell = terminalCellSize();
    if (event->pixelDelta().y() != 0 && cell.height() > 0.0) {
        const auto bounded = std::clamp(
            static_cast<qreal>(event->pixelDelta().y()),
            -cell.height() * maximumWheelRowsPerEvent,
            cell.height() * maximumWheelRowsPerEvent);
        m_wheelPixelRemainder += bounded;
        const auto rows = std::clamp(
            static_cast<int>(m_wheelPixelRemainder / cell.height()),
            -maximumWheelRowsPerEvent,
            maximumWheelRowsPerEvent);
        m_wheelPixelRemainder -= rows * cell.height();
        return -rows;
    }
    if (event->angleDelta().y() != 0) {
        const auto bounded = std::clamp(
            event->angleDelta().y(),
            -wheelRowAngle * maximumWheelRowsPerEvent,
            wheelRowAngle * maximumWheelRowsPerEvent);
        m_wheelAngleRemainder += bounded;
        const auto rows = std::clamp(
            m_wheelAngleRemainder / wheelRowAngle,
            -maximumWheelRowsPerEvent,
            maximumWheelRowsPerEvent);
        m_wheelAngleRemainder -= rows * wheelRowAngle;
        return -rows;
    }
    return 0;
}

TerminalSelectionPointer TerminalView::selectionPointer(const QPoint& cell, const QPointF& position) const
{
    const auto point = gridPoint(position) * devicePixelRatio();
    return {
        .column = static_cast<std::uint16_t>(cell.x()),
        .row = static_cast<std::uint16_t>(cell.y()),
        .x = point.x(),
        .y = point.y(),
    };
}

void TerminalView::pressSelection(const QMouseEvent* event, const QPoint& cell)
{
    if (m_frame == nullptr) {
        return;
    }
    constexpr std::uint64_t nanosecondsPerMillisecond = 1'000'000;
    const auto interval = std::max(0, QGuiApplication::styleHints()->mouseDoubleClickInterval());
    m_selecting = show(m_kernel->pressSelection(
        m_frame->viewportRevision,
        {
            .pointer = selectionPointer(cell, event->position()),
            .timeNs = static_cast<std::uint64_t>(event->timestamp()) * nanosecondsPerMillisecond,
            .repeatIntervalNs = static_cast<std::uint64_t>(interval) * nanosecondsPerMillisecond,
            .repeatDistance = terminalCellSize().width() * devicePixelRatio(),
            .output = event->modifiers().testFlag(Qt::ControlModifier),
        }));
}

void TerminalView::dragSelection(const QPointF& position, const Qt::KeyboardModifiers modifiers)
{
    const auto cell = terminalCellAt(position, CellHitTest::ClampToViewport);
    if (!cell) {
        return;
    }
    const auto size = terminalCellSize() * devicePixelRatio();
    m_selecting = show(m_kernel->dragSelection(
        m_frame->viewportRevision,
        {
            .pointer = selectionPointer(*cell, position),
            .cellWidth = static_cast<std::uint32_t>(std::lround(size.width())),
            .screenHeight = static_cast<std::uint32_t>(std::lround(size.height() * m_frame->rows)),
            .rectangle = modifiers.testFlags(Qt::ControlModifier | Qt::AltModifier),
        }));
    if (!m_selecting) {
        show(m_kernel->clearSelection());
    }
}

void TerminalView::answerClipboardRead(const bool allowed)
{
    const auto read = std::exchange(m_clipboardRead, std::nullopt);
    if (!read) {
        return;
    }
    const auto current = clipboardTarget();
    auto* clipboard = QGuiApplication::clipboard();
    if (allowed && clipboard) {
        const auto mode = read->selection && clipboard->supportsSelection()
            ? QClipboard::Selection : QClipboard::Clipboard;
        const auto text = clipboard->text(mode);
        if (!current())
            return;
        if (!text.isEmpty() && roomForInput(text.size())) {
            const auto bytes = text.toUtf8();
            const auto encodedSize = ((bytes.size() + 2) / 3) * 4;
            if (roomForInput(read->answerPrefix.size() + encodedSize + read->answerTerminator.size())
                && enqueueInput(read->answerPrefix + bytes.toBase64() + read->answerTerminator))
                return;
        }
    }
    if (current())
        (void)enqueueInput(read->answerPrefix + read->answerTerminator);
}

bool TerminalView::copySelection(const QClipboard::Mode mode)
{
    if (m_kernel == nullptr) {
        return false;
    }
    const auto text = m_kernel->selectedText();
    if (!text) {
        refuse(text.error());
        return true;
    }
    if (text->isEmpty()) {
        return false;
    }
    QGuiApplication::clipboard()->setText(*text, mode);
    return true;
}

}
