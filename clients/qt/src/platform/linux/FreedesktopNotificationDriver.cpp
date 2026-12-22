#include "platform/linux/FreedesktopNotificationDriver.hpp"

#include "app/AppActivation.hpp"

#include <QDBusMessage>
#include <QDBusPendingCallWatcher>
#include <QDBusPendingReply>
#include <QVariantMap>

#include <algorithm>
#include <utility>

using namespace Qt::StringLiterals;

namespace kodosi {
namespace {

const auto service = u"org.freedesktop.Notifications"_s;
const auto path = u"/org/freedesktop/Notifications"_s;

QDBusMessage method(const QString& name, const QVariantList& arguments)
{
    auto request = QDBusMessage::createMethodCall(service, path, service, name);
    request.setArguments(arguments);
    return request;
}

}

FreedesktopNotificationDriver::FreedesktopNotificationDriver()
    : m_bus(QDBusConnection::sessionBus())
    , m_service(service, m_bus, QDBusServiceWatcher::WatchForOwnerChange)
{
    m_bus.connect(service, path, service, u"ActionInvoked"_s, this, SLOT(onActionInvoked(uint,QString)));
    m_bus.connect(service, path, service, u"ActivationToken"_s, this, SLOT(onActivationToken(uint,QString)));
    m_bus.connect(service, path, service, u"NotificationClosed"_s, this, SLOT(onNotificationClosed(uint,uint)));
    // The next notification service does not know these numbers.
    connect(&m_service, &QDBusServiceWatcher::serviceOwnerChanged, this, [this](const QString&, const QString& before) {
        if (before.isEmpty())
            return;
        for (const auto& sessionId : std::exchange(m_posted, {}).keys())
            emit closed(sessionId);
    });
}

FreedesktopNotificationDriver::~FreedesktopNotificationDriver()
{
    QList<QDBusPendingCall> closing;
    for (const auto& posted : std::as_const(m_posted)) {
        if (posted.id)
            closing.append(m_bus.asyncCall(method(u"CloseNotification"_s, { posted.id }), 1000));
    }
    for (auto& call : closing)
        call.waitForFinished();
}

void FreedesktopNotificationDriver::post(const DesktopNotification& notification)
{
    auto& posted = m_posted[notification.sessionId];
    posted.number = ++m_number;
    QVariantMap hints { { u"desktop-entry"_s, u"com.kodosi.Kodosi"_s },
        { u"urgency"_s, QVariant::fromValue(uchar(notification.cue == NotificationCue::List ? 0 : 1)) } };
    if (notification.cue == NotificationCue::Sound)
        hints.insert(u"sound-name"_s, u"message-new-instant"_s);
    else
        hints.insert(u"suppress-sound"_s, true);
    const auto request = method(u"Notify"_s,
        { u"Kodosi"_s, posted.id, u"com.kodosi.Kodosi"_s, notification.title, notification.body.toHtmlEscaped(),
            QStringList { u"default"_s, tr("Open Kodosi") }, hints, -1 });
    auto* watcher = new QDBusPendingCallWatcher(m_bus.asyncCall(request, 5000), this);
    connect(watcher, &QDBusPendingCallWatcher::finished, this,
        [this, sessionId = notification.sessionId, number = m_number](QDBusPendingCallWatcher* call) {
            call->deleteLater();
            const QDBusPendingReply<uint> reply = *call;
            const uint id = reply.isError() ? 0 : reply.value();
            const auto posted = m_posted.find(sessionId);
            if (posted == m_posted.end() || posted->number != number) {
                // It came to the screen after it was withdrawn or replaced.
                if (id && find(id) == m_posted.end())
                    close(id);
            } else if (id) {
                posted->id = id;
            } else {
                withdraw(sessionId);
                emit closed(sessionId);
            }
        });
}

void FreedesktopNotificationDriver::withdraw(const QString& sessionId)
{
    if (const auto id = m_posted.take(sessionId).id)
        close(id);
}

void FreedesktopNotificationDriver::onActionInvoked(uint id, const QString& action)
{
    if (const auto posted = find(id); posted != m_posted.end() && action == "default"_L1)
        emit activated(QString(posted.key()), QString(posted->token));
}

void FreedesktopNotificationDriver::onActivationToken(uint id, const QString& token)
{
    if (const auto posted = find(id); posted != m_posted.end() && isSafeActivationToken(token))
        posted->token = token;
}

void FreedesktopNotificationDriver::onNotificationClosed(uint id, uint reason)
{
    constexpr uint expired = 1;
    const auto posted = find(id);
    if (posted == m_posted.end() || reason == expired)
        return;
    const auto sessionId = posted.key();
    m_posted.erase(posted);
    emit closed(sessionId);
}

FreedesktopNotificationDriver::Notifications::iterator FreedesktopNotificationDriver::find(uint id)
{
    return std::ranges::find(m_posted, id, &Posted::id);
}

void FreedesktopNotificationDriver::close(uint id)
{
    m_bus.call(method(u"CloseNotification"_s, { id }), QDBus::NoBlock);
}

}
