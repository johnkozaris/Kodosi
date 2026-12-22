#pragma once

#include <QObject>
#include <QString>

namespace kodosi {

enum class NotificationCue { Sound, Banner, List };

struct DesktopNotification {
    QString sessionId;
    QString title;
    QString body;
    NotificationCue cue = NotificationCue::List;
};

/// Shows one notification for a session. A newer one takes its place.
class DesktopNotificationDriver : public QObject {
    Q_OBJECT

public:
    using QObject::QObject;

    virtual void post(const DesktopNotification& notification) = 0;
    virtual void withdraw(const QString& sessionId) = 0;

signals:
    /// The person opened it.
    void activated(const QString& sessionId, const QString& activationToken);
    void closed(const QString& sessionId);
};

}
