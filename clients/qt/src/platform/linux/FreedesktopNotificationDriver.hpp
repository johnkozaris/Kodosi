#pragma once

#include "platform/DesktopNotificationDriver.hpp"

#include <QDBusConnection>
#include <QDBusServiceWatcher>
#include <QHash>

namespace kodosi {

class FreedesktopNotificationDriver final : public DesktopNotificationDriver {
    Q_OBJECT

public:
    FreedesktopNotificationDriver();
    ~FreedesktopNotificationDriver() override;

    void post(const DesktopNotification& notification) override;
    void withdraw(const QString& sessionId) override;

private slots:
    void onActionInvoked(uint id, const QString& action);
    void onActivationToken(uint id, const QString& token);
    void onNotificationClosed(uint id, uint reason);

private:
    struct Posted {
        quint64 number = 0;
        /// 0 until the desktop answers.
        uint id = 0;
        /// With it the desktop lets the window come to the front.
        QString token;
    };
    using Notifications = QHash<QString, Posted>;

    QDBusConnection m_bus;
    QDBusServiceWatcher m_service;
    Notifications m_posted;
    quint64 m_number = 0;

    [[nodiscard]] Notifications::iterator find(uint id);
    void close(uint id);
};

}
