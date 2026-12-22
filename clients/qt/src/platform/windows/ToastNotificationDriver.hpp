#pragma once

#include "platform/DesktopNotificationDriver.hpp"

#include <QHash>

#include <memory>

namespace kodosi {

class ToastNotificationDriver final : public DesktopNotificationDriver {
    Q_OBJECT

public:
    ToastNotificationDriver();
    ~ToastNotificationDriver() override;

    void post(const DesktopNotification& notification) override;
    void withdraw(const QString& sessionId) override;

private:
    struct Relay;

    std::shared_ptr<Relay> m_relay;
    /// By session, the number of its newest toast.
    QHash<QString, quint64> m_posted;
    quint64 m_number = 0;

    void forget(const QString& sessionId, quint64 number);
};

}
