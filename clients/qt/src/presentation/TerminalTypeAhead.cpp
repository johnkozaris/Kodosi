#include "presentation/TerminalTypeAhead.hpp"

#include <QClipboard>
#include <QGuiApplication>
#include <QInputMethodEvent>
#include <QKeyEvent>

#include <chrono>

namespace kodosi {
namespace {

constexpr std::size_t maximumKeys = 512;

}

TerminalTypeAhead::TerminalTypeAhead(QObject* parent)
    : QObject(parent)
{
    m_expiry.setSingleShot(true);
    m_expiry.setInterval(std::chrono::seconds(2));
    connect(&m_expiry, &QTimer::timeout, this, &TerminalTypeAhead::drop);
}

void TerminalTypeAhead::hold(QWindow* window, const QString& request)
{
    drop();
    if (!window || request.isEmpty())
        return;
    m_request = request;
    m_window = window;
    // A shortcut in Notes opens the session in the main window. Notes still gets the keys until that one is active.
    if (auto* focused = QGuiApplication::focusWindow(); focused != window)
        m_left = focused;
    // IME commits go directly to the focused object, shortcuts to the shortcut owner.
    QCoreApplication::instance()->installEventFilter(this);
    m_expiry.start();
}

void TerminalTypeAhead::expect(const QString& request, const QString& sessionId)
{
    if (!holding() || request != m_request)
        return;
    if (sessionId.isEmpty())
        drop();
    else
        m_terminal = sessionId;
}

void TerminalTypeAhead::deliver(const QString& sessionId, QObject* target, std::function<bool()> accepts)
{
    if (!holding() || sessionId.isEmpty() || sessionId != m_terminal)
        return;
    // Keep capturing until the focus change has finished. A cancelled launch owns no later keys.
    QMetaObject::invokeMethod(this, [this, request = m_request, receiver = QPointer<QObject>(target), accepts = std::move(accepts)] {
        if (m_request != request)
            return;
        const auto window = m_window;
        auto keys = std::move(m_keys);
        drop();
        for (const auto& key : keys) {
            if (!window || !receiver || window->focusObject() != receiver || (accepts && !accepts()))
                break;
            QCoreApplication::sendEvent(receiver, key.get());
        }
    }, Qt::QueuedConnection);
}

void TerminalTypeAhead::drop()
{
    m_expiry.stop();
    if (auto* app = QCoreApplication::instance())
        app->removeEventFilter(this);
    disconnect(m_clipboardWatch);
    m_clipboardWatch = {};
    m_clipboardChanged = false;
    m_watchSelection = false;
    m_window = nullptr;
    m_left = nullptr;
    m_request.clear();
    m_terminal.clear();
    m_pressed.clear();
    m_keys.clear();
}

bool TerminalTypeAhead::eventFilter(QObject* target, QEvent* event)
{
    const auto type = event->type();
    if (!m_window || type == QEvent::Shortcut || type == QEvent::MouseButtonPress || type == QEvent::TouchBegin
        || (target == m_window && type == QEvent::WindowDeactivate)) {
        drop();
        return false;
    }
    const auto typedIn = [target](const QWindow* window) {
        return window && (target == window || target == window->focusObject());
    };
    const bool typed = typedIn(m_window) || typedIn(m_left);
    // Never submit a partial message after its pending paste became invalid.
    if (m_clipboardChanged && (type == QEvent::KeyPress || type == QEvent::KeyRelease || type == QEvent::InputMethod))
        return typed;
    if (type == QEvent::InputMethod && typed) {
        const auto commit = static_cast<QInputMethodEvent*>(event)->commitString();
        if (!commit.isEmpty() && m_keys.size() < maximumKeys) {
            auto input = std::make_unique<QInputMethodEvent>();
            input->setCommitString(commit);
            m_keys.push_back(std::move(input));
        }
        return true;
    }
    if (target != m_window && target != m_left)
        return false;
    if (type != QEvent::KeyPress && type != QEvent::KeyRelease)
        return false;
    const auto* pressed = static_cast<QKeyEvent*>(event);
    const auto key = pressed->key();
    if (type == QEvent::KeyRelease && !m_pressed.remove(key))
        return false;
    if (type == QEvent::KeyPress) {
        m_pressed.insert(key);
        const bool paste = pressed->matches(QKeySequence::Paste)
            || (key == Qt::Key_V && pressed->modifiers() == (Qt::ControlModifier | Qt::ShiftModifier));
        if (paste && key == Qt::Key_Insert)
            m_watchSelection = true;
        if (paste && !m_clipboardWatch) {
            m_clipboardWatch = connect(QGuiApplication::clipboard(), &QClipboard::changed, this,
                [this, beforePaste = m_keys.size()](QClipboard::Mode mode) {
                    const bool relevant = mode == QClipboard::Clipboard || (m_watchSelection && mode == QClipboard::Selection);
                    if (!relevant || m_clipboardChanged)
                        return;
                    m_keys.resize(beforePaste);
                    m_clipboardChanged = true;
                });
        }
    }
    if (m_keys.size() < maximumKeys)
        m_keys.emplace_back(event->clone());
    return true;
}

}
