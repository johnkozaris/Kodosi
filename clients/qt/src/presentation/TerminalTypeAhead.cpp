#include "presentation/TerminalTypeAhead.hpp"

#include <QCoreApplication>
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
    m_window->installEventFilter(this);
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

void TerminalTypeAhead::deliver(const QString& sessionId, QObject* target)
{
    if (!holding() || sessionId.isEmpty() || sessionId != m_terminal)
        return;
    auto keys = std::move(m_keys);
    const auto window = m_window;
    drop();
    if (keys.empty() || !target)
        return;
    // The focus change finishes after the QML callback. Never forward a key
    // through the window to whichever editor happens to be active by then.
    QMetaObject::invokeMethod(this, [window, receiver = QPointer<QObject>(target), keys = std::move(keys)] {
        for (const auto& key : keys) {
            if (!window || !receiver || window->focusObject() != receiver)
                break;
            QCoreApplication::sendEvent(receiver, key.get());
        }
    }, Qt::QueuedConnection);
}

void TerminalTypeAhead::drop()
{
    m_expiry.stop();
    if (m_window)
        m_window->removeEventFilter(this);
    m_window = nullptr;
    m_request.clear();
    m_terminal.clear();
    m_pressed.clear();
    m_keys.clear();
}

bool TerminalTypeAhead::eventFilter(QObject*, QEvent* event)
{
    const auto type = event->type();
    if (type == QEvent::WindowDeactivate || type == QEvent::MouseButtonPress || type == QEvent::TouchBegin)
        drop();
    if (type != QEvent::KeyPress && type != QEvent::KeyRelease)
        return false;
    const auto key = static_cast<QKeyEvent*>(event)->key();
    if (type == QEvent::KeyRelease && !m_pressed.remove(key))
        return false;
    if (type == QEvent::KeyPress)
        m_pressed.insert(key);
    if (m_keys.size() < maximumKeys)
        m_keys.emplace_back(event->clone());
    return true;
}

}
