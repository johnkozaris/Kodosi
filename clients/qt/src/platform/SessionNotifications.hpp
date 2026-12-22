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
    void sessionRequested(QString sessionId, QString activationToken);

private:
    enum class Origin { Mark, Program };
    struct Context {
        QString sessionId;
        QString runtimeIncarnationId;
        Origin origin = Origin::Mark;
    };

    SessionCatalogModel& m_sessions;
    DesktopNotificationDriver& m_driver;
    QHash<QString, Context> m_contexts;
    bool m_notifies = true;

    void post(const Context& context, const QString& body, const QJsonObject& event);
    void remove(const QString& key);
    void prune();
    [[nodiscard]] bool current(const Context& context) const;
};

}
