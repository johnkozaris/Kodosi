#pragma once

#include <QEvent>
#include <QObject>
#include <QPointer>
#include <QSet>
#include <QString>
#include <QTimer>
#include <QWindow>

#include <memory>
#include <vector>

namespace kodosi {

class TerminalTypeAhead final : public QObject {
public:
    explicit TerminalTypeAhead(QObject* parent = nullptr);

    bool holding() const { return m_expiry.isActive(); }
    void hold(QWindow* window, const QString& request);
    void expect(const QString& request, const QString& sessionId);
    void deliver(const QString& sessionId, QObject* target);
    void drop();

protected:
    bool eventFilter(QObject* target, QEvent* event) override;

private:
    QTimer m_expiry;
    QPointer<QWindow> m_window;
    QString m_request;
    QString m_terminal;
    QSet<int> m_pressed;
    std::vector<std::unique_ptr<QEvent>> m_keys;
};

}
