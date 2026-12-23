#pragma once

#include <QEvent>
#include <QObject>
#include <QPointer>
#include <QSet>
#include <QString>
#include <QTimer>
#include <QWindow>

#include <functional>
#include <memory>
#include <vector>

namespace kodosi {

/// Keeps what the person types until the session that they opened for it is there.
class TerminalTypeAhead final : public QObject {
public:
    explicit TerminalTypeAhead(QObject* parent = nullptr);

    [[nodiscard]] bool holding() const { return m_expiry.isActive(); }
    [[nodiscard]] bool holdsFor(const QString& sessionId) const { return holding() && m_terminal == sessionId; }
    /// Keeps what is typed into the window from now on. The number stands for these keys.
    int hold(QWindow* window);
    /// Names the session that the keys are for. Without one, nothing gets them.
    void expect(int keys, const QString& sessionId);
    void deliver(const QString& sessionId, QObject* target, std::function<bool()> accepts = {});
    void drop();

protected:
    bool eventFilter(QObject* target, QEvent* event) override;

private:
    QTimer m_expiry;
    QPointer<QWindow> m_window;
    QPointer<QWindow> m_left;
    int m_count = 0;
    int m_held = 0;
    QString m_terminal;
    QMetaObject::Connection m_clipboardWatch;
    bool m_clipboardChanged = false;
    bool m_watchSelection = false;
    QSet<int> m_pressed;
    std::vector<std::unique_ptr<QEvent>> m_keys;
};

}
