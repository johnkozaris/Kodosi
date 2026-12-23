#include "terminal/TerminalView.hpp"

#include "presentation/AgentPictures.hpp"

#include <kodosi_runtime.h>

#include <QCoreApplication>
#include <QDir>
#include <QDropEvent>
#include <QGuiApplication>
#include <QInputMethodEvent>
#include <QKeyEvent>
#include <QMimeData>
#include <QPointer>
#include <QQuickWindow>
#include <QThreadPool>

#include <algorithm>
#include <utility>

using namespace Qt::StringLiterals;

namespace kodosi {
namespace {

constexpr qsizetype mostWaitingBytes = 1024 * 1024;
constexpr std::size_t mostWaitingParts = 1024;

std::optional<TerminalScroll> historyScroll(const QKeyEvent& event, int page)
{
    using enum TerminalScroll::By;
    const auto key = event.key();
    if (event.modifiers() == Qt::ShiftModifier) {
        if (key == Qt::Key_PageUp || key == Qt::Key_PageDown)
            return TerminalScroll { Rows, key == Qt::Key_PageUp ? -page : page };
        if (key == Qt::Key_Home || key == Qt::Key_End)
            return TerminalScroll { key == Qt::Key_Home ? ToTop : ToBottom };
    } else if (event.modifiers() == (Qt::ControlModifier | Qt::ShiftModifier) && (key == Qt::Key_Up || key == Qt::Key_Down)) {
        return TerminalScroll { Prompts, key == Qt::Key_Up ? -1 : 1 };
    }
    return std::nullopt;
}

QSet<int>& appKeys()
{
    static QSet<int> keys;
    return keys;
}

bool pastes(const QKeyEvent& event)
{
    const auto modifiers = event.modifiers();
    return (event.key() == Qt::Key_V && modifiers == (Qt::ControlModifier | Qt::ShiftModifier))
        || (event.matches(QKeySequence::Paste) && !modifiers.testFlag(Qt::ControlModifier));
}

QClipboard::Mode clipboardMode(bool selection)
{
    return selection && QGuiApplication::clipboard()->supportsSelection() ? QClipboard::Selection : QClipboard::Clipboard;
}

/// The modifiers that are down once this key has moved.
Qt::KeyboardModifiers modifiersAfter(const QKeyEvent& event)
{
    const auto key = event.key();
    const auto modifier = key == Qt::Key_Shift ? Qt::ShiftModifier
        : key == Qt::Key_Control               ? Qt::ControlModifier
        : key == Qt::Key_Alt                   ? Qt::AltModifier
        : key == Qt::Key_Meta                  ? Qt::MetaModifier
                                               : Qt::NoModifier;
    auto modifiers = event.modifiers();
    return modifiers.setFlag(modifier, event.type() == QEvent::KeyPress);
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
    for (const auto& key : keys)
        appKeys().insert(key[0].toCombined());
}

bool TerminalView::event(QEvent* event)
{
    if (event->type() == QEvent::ShortcutOverride && hasActiveFocus() && interactionAvailable()) {
        const auto* key = static_cast<QKeyEvent*>(event);
        const auto modifiers = key->modifiers();
        if ((modifiers == Qt::ControlModifier || modifiers == Qt::AltModifier || modifiers == Qt::NoModifier)
            && !appKeys().contains(key->keyCombination().toCombined())) {
            event->accept();
            return true;
        }
    }
    return QQuickItem::event(event);
}

void TerminalView::keyPressEvent(QKeyEvent* event)
{
    updatePointer(modifiersAfter(*event));
    event->setAccepted(terminalReady() && interactionAvailable() && pressKey(*event));
}

bool TerminalView::pressKey(QKeyEvent& event)
{
    const auto taken = [&] {
        if (event.key() == Qt::Key_C && event.modifiers().testFlags(Qt::ControlModifier | Qt::ShiftModifier)
            && copySelection(QClipboard::Clipboard))
            return true;
        if (const auto scroll = historyScroll(event, m_frame->rows)) {
            show(m_terminal->kernel->scroll(*scroll));
            return true;
        }
        if (!pastes(event))
            return false;
        if (!event.isAutoRepeat())
            paste(clipboardMode(event.key() == Qt::Key_Insert));
        return true;
    }();
    if (taken)
        m_takenKeys.insert(event.key());
    if (taken || !m_canSendInput)
        return taken;
    auto text = event.text();
    const auto first = std::exchange(m_highSurrogate, {});
    if (text.size() == 1 && text.front().isHighSurrogate()) {
        m_highSurrogate = text.front();
        return true;
    }
    if (!first.isNull() && text.size() == 1 && text.front().isLowSurrogate())
        text.prepend(first);
    if (sendKey(event, event.isAutoRepeat() ? TerminalKeyAction::Repeat : TerminalKeyAction::Press))
        return true;
    // A key that the terminal does not know only types its text.
    const bool types = !text.isEmpty() && !event.modifiers().testAnyFlags(Qt::ControlModifier | Qt::AltModifier | Qt::MetaModifier)
        && std::ranges::none_of(text, [](QChar character) { return character.category() == QChar::Other_Control; });
    if (types)
        enqueueInput(text.toUtf8());
    return types;
}

void TerminalView::keyReleaseEvent(QKeyEvent* event)
{
    updatePointer(modifiersAfter(*event));
    const bool taken = m_takenKeys.contains(event->key());
    if (taken && !event->isAutoRepeat())
        m_takenKeys.remove(event->key());
    event->setAccepted(taken || event->isAutoRepeat() || (takesInput() && sendKey(*event, TerminalKeyAction::Release)));
}

bool TerminalView::sendKey(const QKeyEvent& event, TerminalKeyAction action)
{
    const auto key = terminalKey(event);
    if (!key || !takesInput())
        return false;
    auto text = event.text();
    if (key->character == 0) {
        text.clear();
    } else if (!text.isEmpty() && (text.size() != 1 || text.front() < u' ' || text.front() == u'\x7f')) {
        const QChar character(static_cast<char16_t>(key->character));
        text = event.modifiers().testFlag(Qt::ShiftModifier) ? character.toUpper() : character;
    }
    if (auto encoded = m_terminal->kernel->encodeKey({ .key = *key, .action = action, .text = text, .modifiers = event.modifiers() }))
        enqueueInput(std::move(*encoded));
    else
        refuse(encoded.error());
    return true;
}

void TerminalView::inputMethodEvent(QInputMethodEvent* event)
{
    event->setAccepted(takesInput());
    if (!event->isAccepted())
        return;
    enqueueInput(event->commitString().toUtf8());
    if (std::exchange(m_preedit, event->preeditString()) != event->preeditString())
        update();
}

QVariant TerminalView::inputMethodQuery(Qt::InputMethodQuery query) const
{
    switch (query) {
    case Qt::ImEnabled:
        return takesInput();
    case Qt::ImFont:
        return m_font;
    case Qt::ImCursorRectangle:
        return m_frame ? cellRect(m_frame->cursor.column, m_frame->cursor.row) : QRectF {};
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

bool TerminalView::roomForInput(qsizetype bytes)
{
    if (bytes <= mostWaitingBytes - m_terminal->inputBytes && m_terminal->input.size() < mostWaitingParts)
        return true;
    emit operationError(tr("The terminal input queue is full, so Kodosi did not take the input."));
    return false;
}

bool TerminalView::enqueueInput(QByteArray bytes)
{
    const auto terminal = m_terminal;
    if (!takesInput() || bytes.isEmpty() || !roomForInput(bytes.size())
        || !show(terminal->kernel->scroll({ TerminalScroll::By::ToBottom })) || m_terminal != terminal)
        return false;
    terminal->inputBytes += bytes.size();
    terminal->input.push_back(std::move(bytes));
    sendInput();
    return true;
}

void TerminalView::sendInput()
{
    auto& terminal = *m_terminal;
    auto& input = terminal.input;
    if (terminal.inputWaits || !takesInput())
        return;
    for (int sent = 0; sent < 64 && !input.empty(); ++sent) {
        const auto result = terminal.runtime.sendTerminalInput(terminal.surface.subscription, terminal.incarnationId, input.front());
        if (!result && result.error().code == KODOSI_FFI_BUSY) {
            terminal.inputWaits = true;
            return notTaken(result.error());
        }
        if (!result) {
            clearInput();
            emit operationError(result.error().message);
            return;
        }
        terminal.inputBytes -= input.front().size();
        input.pop_front();
    }
    if (!input.empty())
        m_catchUp.start(0);
}

void TerminalView::clearInput()
{
    ++m_inputGeneration;
    if (!m_terminal)
        return;
    m_terminal->input.clear();
    m_terminal->inputBytes = 0;
    m_terminal->inputWaits = false;
}

/// The clipboard of another program can take a while, and the app goes on meanwhile. Nothing when the view has no
/// place any more for what was asked for.
auto TerminalView::inputTarget()
{
    return [view = QPointer(this), generation = m_inputGeneration] {
        return view && generation == view->m_inputGeneration ? view.data() : nullptr;
    };
}

void TerminalView::paste(QClipboard::Mode mode)
{
    if (!takesInput())
        return;
    const auto target = inputTarget();
    const QPointer<const QMimeData> mime(QGuiApplication::clipboard()->mimeData(mode));
    const auto files = target() && mime ? localFiles(*mime) : QStringList {};
    const auto text = target() && mime && files.isEmpty() ? mime->text().toUtf8() : QByteArray {};
    if (!target() || !mime)
        return;
    if (!files.isEmpty()) {
        emit filesPasted(files);
    } else if (text.isEmpty()) {
        pastePicture(*mime);
    } else if (roomForInput(text.size())) {
        if (auto encoded = m_terminal->kernel->encodePaste(text))
            enqueueInput(std::move(*encoded));
        else
            refuse(encoded.error());
    }
}

void TerminalView::pastePicture(const QMimeData& mime)
{
    const auto target = inputTarget();
    auto source = pictureIn(mime);
    if (!source || !target())
        return;
    QThreadPool::globalInstance()->start([target, source = std::move(source), file = agentPictureFile()] {
        const auto picture = source();
        const bool ready = picture && readyPicture(*picture, file).has_value();
        QMetaObject::invokeMethod(QCoreApplication::instance(), [target, ready, file] {
            auto* view = target();
            if (!ready || !view || !view->takesInput()) {
                removePictureFiles({ file });
                if (!ready && view && view->takesInput())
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
    return takesInput() && event.possibleActions().testFlag(Qt::CopyAction) && !localFiles(*event.mimeData()).isEmpty();
}

void TerminalView::dragEnterEvent(QDragEnterEvent* event)
{
    dragMoveEvent(event);
}

void TerminalView::dragMoveEvent(QDragMoveEvent* event)
{
    event->setDropAction(Qt::CopyAction);
    event->setAccepted(takesFiles(*event));
}

void TerminalView::dropEvent(QDropEvent* event)
{
    event->setDropAction(Qt::CopyAction);
    event->setAccepted(takesFiles(*event));
    if (event->isAccepted())
        emit filesPasted(localFiles(*event->mimeData()));
}

void TerminalView::applyClipboard(const TerminalClipboardOperations& operations)
{
    const auto target = inputTarget();
    auto* clipboard = QGuiApplication::clipboard();
    bool asks = false;
    for (const auto& operation : operations) {
        if (!target())
            return;
        const auto mode = clipboardMode(operation.selection);
        if (operation.write && operation.write->isEmpty()) {
            clipboard->clear(mode);
        } else if (operation.write) {
            clipboard->setText(*operation.write, mode);
        } else if (!m_clipboardRead && hasActiveFocus() && window()->isActive() && takesInput()) {
            m_clipboardRead = operation;
            asks = m_asksBeforeClipboardRead;
            if (!asks)
                answerClipboardRead(true);
        }
    }
    if (asks && target())
        emit clipboardReadRequested();
}

void TerminalView::answerClipboardRead(bool allowed)
{
    const auto read = std::exchange(m_clipboardRead, std::nullopt);
    if (!read)
        return;
    const auto target = inputTarget();
    auto text = allowed ? QGuiApplication::clipboard()->text(clipboardMode(read->selection)).toUtf8().toBase64() : QByteArray {};
    if (!target() || !m_terminal)
        return;
    if (!text.isEmpty() && !roomForInput(read->answerPrefix.size() + text.size() + read->answerTerminator.size()))
        text.clear();
    enqueueInput(read->answerPrefix + text + read->answerTerminator);
}

bool TerminalView::copySelection(QClipboard::Mode mode)
{
    if (!m_terminal)
        return false;
    const auto text = m_terminal->kernel->selectedText();
    if (!text)
        refuse(text.error());
    else if (!text->isEmpty())
        QGuiApplication::clipboard()->setText(*text, mode);
    return !text || !text->isEmpty();
}

void TerminalView::copyText(const QString& text)
{
    QGuiApplication::clipboard()->setText(text);
}

}
