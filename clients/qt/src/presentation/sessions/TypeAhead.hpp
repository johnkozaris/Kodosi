#pragma once

#include <QDeadlineTimer>
#include <QEvent>
#include <QObject>
#include <QPointer>
#include <QSet>
#include <QString>
#include <QTimer>
#include <QWindow>

#include <functional>
#include <memory>
#include <optional>
#include <vector>

namespace kodosi {

/// What a person types at a session that they picked, until the session has the keyboard. It goes in as a whole or not at
/// all: a command that lost its first letters could still run.
class TypeAhead final : public QObject {
public:
    explicit TypeAhead(QObject* parent = nullptr);

    /// What the person types into the window from now on waits for this session.
    void hold(QWindow* window, const QString& session);
    [[nodiscard]] bool holdsFor(const QString& session) const { return m_keys && m_session == session; }
    /// The session that the person types in takes no keys until its connection is back. What they type there goes nowhere,
    /// and so does the rest of that line.
    void lose(QWindow* window, const QString& session);
    /// The session that the person started has its name now. Without one it did not start.
    void follow(const QString& started, const QString& session);
    /// The session has the keyboard now. What it does not accept is lost.
    void deliver(const QString& session, QObject* target, std::function<bool()> accepts = {});
    void drop();

protected:
    bool eventFilter(QObject* target, QEvent* event) override;

private:
    struct Line {
        QDeadlineTimer pause;
        bool lost = false;
    };

    QTimer m_expiry;
    QPointer<QWindow> m_window;
    QPointer<QWindow> m_left;
    QString m_session;
    /// Empty once it took too long.
    std::optional<std::vector<std::unique_ptr<QEvent>>> m_keys;
    /// The line that the person types, until it ends. It is lost when a key of it went nowhere.
    std::optional<Line> m_line;
    bool m_arrived = false;
    QSet<int> m_pressed;
    QMetaObject::Connection m_clipboardWatch;
    bool m_watchesSelection = false;

    [[nodiscard]] bool lineIsLost() const { return m_line && m_line->lost && !m_line->pause.hasExpired(); }
    /// True when the key goes no further: it waits, or its line is lost.
    bool takes(std::unique_ptr<QEvent> key, bool endsLine);
    void watchClipboard(bool selection);
    /// The person turned to something else. What they type next begins a new line.
    void interrupt();
    /// Too late for what was typed so far.
    void giveUp();
};

}
