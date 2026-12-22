#pragma once

#include "platform/DesktopNotificationDriver.hpp"

#include <QHash>
#include <QJsonObject>
#include <QObject>

namespace kodosi {

class CommandSink;
class SessionCatalogModel;

/// The notifications of sessions that wait for the person, or whose program sent one.
class SessionNotifications final : public QObject {
    Q_OBJECT

public:
    SessionNotifications(CommandSink& commands, SessionCatalogModel& sessions, DesktopNotificationDriver& driver);

    void setNotifies(bool notifies);

signals:
    void sessionRequested(const QString& sessionId, const QString& activationToken);

private:
    SessionCatalogModel& m_sessions;
    DesktopNotificationDriver& m_driver;
    /// By session, the run whose program sent the notification. Empty when the session itself waits for the person.
    QHash<QString, QString> m_shown;
    bool m_notifies = true;

    void post(const QString& sessionId, const QString& run, const QString& body, const QJsonObject& event);
    void withdraw(const QString& sessionId);
    void prune();
    [[nodiscard]] bool stands(const QString& sessionId, const QString& run) const;
};

}
