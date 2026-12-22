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

class TerminalTypeAhead final : public QObject {
public:
    explicit TerminalTypeAhead(QObject* parent = nullptr);

    bool holding() const { return m_expiry.isActive(); }
    void hold(QWindow* window, const QString& request);
    void expect(const QString& request, const QString& sessionId);
    void deliver(const QString& sessionId, QObject* target, std::function<bool()> accepts = {});
    void drop();

protected:
    bool eventFilter(QObject* target, QEvent* event) override;

private:
    QTimer m_expiry;
    QPointer<QWindow> m_window;
    QPointer<QWindow> m_left;
    QString m_request;
    QString m_terminal;
    QMetaObject::Connection m_clipboardWatch;
    bool m_clipboardChanged = false;
    bool m_watchSelection = false;
    QSet<int> m_pressed;
    std::vector<std::unique_ptr<QEvent>> m_keys;
};

}
