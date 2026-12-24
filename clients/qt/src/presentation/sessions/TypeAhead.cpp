#include "presentation/sessions/TypeAhead.hpp"

#include <QClipboard>
#include <QGuiApplication>
#include <QInputMethodEvent>
#include <QKeyEvent>

#include <algorithm>
#include <array>
#include <chrono>
#include <utility>

namespace kodosi {
namespace {

/// After this time nobody expects their words to arrive.
constexpr auto patience = std::chrono::seconds(2);
/// Who stops typing for this time begins a new line.
constexpr auto pause = std::chrono::seconds(1);
constexpr std::size_t mostKeys = 256;

bool isModifier(int key)
{
    constexpr std::array modifiers { Qt::Key_Shift, Qt::Key_Control, Qt::Key_Alt, Qt::Key_AltGr, Qt::Key_Meta, Qt::Key_CapsLock };
    return std::ranges::contains(modifiers, key);
}

bool endsLine(const QKeyEvent& event)
{
    const auto key = event.key();
    return key == Qt::Key_Return || key == Qt::Key_Enter || key == Qt::Key_Escape
        || (key == Qt::Key_C && event.modifiers() == Qt::ControlModifier);
}

bool pastes(const QKeyEvent& event)
{
    return event.matches(QKeySequence::Paste)
        || (event.key() == Qt::Key_V && event.modifiers() == (Qt::ControlModifier | Qt::ShiftModifier));
}
}

TypeAhead::TypeAhead(QObject* parent)
    : QObject(parent)
{
    m_expiry.setSingleShot(true);
    m_expiry.setInterval(patience);
    connect(&m_expiry, &QTimer::timeout, this, &TypeAhead::giveUp);
}

void TypeAhead::hold(QWindow* window, const QString& session)
{
    if (holdsFor(session))
        return;
    const auto line = m_session == session ? m_line : std::nullopt;
    drop();
    if (!window || session.isEmpty())
        return;
    m_session = session;
    m_line = line;
    m_keys.emplace();
    m_window = window;
    // A shortcut in Notes opens the session in the main window. Notes still gets the keys until that one is active.
    if (auto* focused = QGuiApplication::focusWindow(); focused != window)
        m_left = focused;
    // IME commits go directly to the focused object, shortcuts to the shortcut owner.
    QCoreApplication::instance()->installEventFilter(this);
    m_expiry.start();
}

void TypeAhead::lose(QWindow* window, const QString& session)
{
    if (m_keys)
        return;
    hold(window, session);
    giveUp();
}

void TypeAhead::follow(const QString& started, const QString& session)
{
    if (m_session != started)
        return;
    if (session.isEmpty())
        drop();
    else
        m_session = session;
}

void TypeAhead::deliver(const QString& session, QObject* target, std::function<bool()> accepts)
{
    if (session.isEmpty() || session != m_session)
        return;
    // The keys wait until the focus change has finished.
    QMetaObject::invokeMethod(this, [this, session, receiver = QPointer<QObject>(target), accepts = std::move(accepts)] {
        const auto window = m_window;
        const auto takesKeys = [&] { return window && receiver && window->focusObject() == receiver; };
        if (m_session != session || !takesKeys())
            return;
        if (lineIsLost() || (accepts && !accepts())) {
            giveUp();
            m_arrived = true;
            return;
        }
        const auto keys = std::exchange(m_keys, {});
        drop();
        if (!keys)
            return;
        for (const auto& key : *keys) {
            QCoreApplication::sendEvent(receiver, key.get());
            if (!takesKeys() || (accepts && !accepts()))
                break;
        }
    }, Qt::QueuedConnection);
}

void TypeAhead::drop()
{
    giveUp();
    if (auto* app = QCoreApplication::instance())
        app->removeEventFilter(this);
    m_window = nullptr;
    m_left = nullptr;
    m_session.clear();
    m_line.reset();
    m_arrived = false;
    m_pressed.clear();
}

void TypeAhead::interrupt()
{
    giveUp();
    m_line.reset();
    if (m_arrived)
        drop();
}

void TypeAhead::giveUp()
{
    m_expiry.stop();
    disconnect(m_clipboardWatch);
    m_clipboardWatch = {};
    m_watchesSelection = false;
    m_keys.reset();
    if (m_line)
        m_line->lost = true;
}

bool TypeAhead::takes(std::unique_ptr<QEvent> key, bool endsLine)
{
    const bool lost = lineIsLost();
    const bool waits = m_keys && !lost;
    m_line = endsLine ? std::nullopt : std::optional(Line { .pause = QDeadlineTimer(pause), .lost = !waits });
    if (waits) {
        m_keys->push_back(std::move(key));
        if (m_keys->size() >= mostKeys)
            giveUp();
        return true;
    }
    if (!m_arrived)
        return m_keys.has_value();
    if (endsLine || !lost)
        drop();
    return lost;
}

void TypeAhead::watchClipboard(bool selection)
{
    m_watchesSelection = m_watchesSelection || selection;
    if (m_clipboardWatch)
        return;
    // A paste that waits is about what was there when the person pressed it.
    m_clipboardWatch = connect(QGuiApplication::clipboard(), &QClipboard::changed, this, [this](QClipboard::Mode mode) {
        if (mode == QClipboard::Clipboard || (m_watchesSelection && mode == QClipboard::Selection))
            giveUp();
    });
}

bool TypeAhead::eventFilter(QObject* target, QEvent* event)
{
    const auto type = event->type();
    if (!m_window) {
        drop();
        return false;
    }
    if (type == QEvent::Shortcut || type == QEvent::MouseButtonPress || type == QEvent::TouchBegin
        || (target == m_window && type == QEvent::WindowDeactivate)) {
        interrupt();
        return false;
    }
    if (type == QEvent::InputMethod) {
        const auto typedIn = [target](const QWindow* window) {
            return window && (target == window || target == window->focusObject());
        };
        if (!typedIn(m_window) && !typedIn(m_left))
            return false;
        const auto words = static_cast<QInputMethodEvent*>(event)->commitString();
        if (words.isEmpty())
            return m_keys.has_value();
        auto commit = std::make_unique<QInputMethodEvent>();
        commit->setCommitString(words);
        return takes(std::move(commit), false);
    }
    if ((target != m_window && target != m_left) || (type != QEvent::KeyPress && type != QEvent::KeyRelease))
        return false;
    const auto& typed = *static_cast<QKeyEvent*>(event);
    const auto key = typed.key();
    if (type == QEvent::KeyRelease ? m_pressed.remove(key) : isModifier(key) && m_keys) {
        if (m_keys)
            m_keys->emplace_back(event->clone());
        if (type == QEvent::KeyPress)
            m_pressed.insert(key);
        return true;
    }
    if (type == QEvent::KeyRelease || isModifier(key) || !takes(std::unique_ptr<QEvent>(event->clone()), endsLine(typed)))
        return false;
    m_pressed.insert(key);
    if (m_keys && pastes(typed))
        watchClipboard(key == Qt::Key_Insert);
    return true;
}

}
