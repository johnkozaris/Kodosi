#pragma once

#include "platform/DesktopNotificationDriver.hpp"

#include <QHash>

#include <memory>

namespace kodosi {

class ToastNotificationDriver final : public DesktopNotificationDriver {
    Q_OBJECT

public:
    explicit ToastNotificationDriver(QObject* parent = nullptr);
    ~ToastNotificationDriver() override;

    void post(const DesktopNotification& notification) override;
    void withdraw(const QString& key) override;

private:
    struct Relay;
    struct Posted {
        QString computer;
        quint64 generation;
    };

    std::shared_ptr<Relay> m_relay;
    QHash<QString, Posted> m_posted;
    quint64 m_generation = 0;

    void closed(const QString& key, quint64 generation);
};

}
