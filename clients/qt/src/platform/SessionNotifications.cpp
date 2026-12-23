#include "platform/SessionNotifications.hpp"

#include "presentation/SessionCatalogModel.hpp"
#include "runtime/CommandSink.hpp"

using namespace Qt::StringLiterals;

namespace kodosi {

SessionNotifications::SessionNotifications(CommandSink& commands, SessionCatalogModel& sessions, DesktopNotificationDriver& driver)
    : m_sessions(sessions)
    , m_driver(driver)
{
    commands.hear("term.attention"_L1, this, [this](const QJsonObject& event) {
        const auto id = event["sessionId"_L1].toString();
        if (const auto* session = m_sessions.session(id))
            post(id, {}, session->attentionText, event);
    });
    commands.hear("term.notification"_L1, this, [this](const QJsonObject& event) {
        const auto id = event["sessionId"_L1].toString();
        QStringList words { event["title"_L1].toString().simplified(), event["body"_L1].toString().simplified() };
        if (const auto* session = m_sessions.session(id); session && words.first() == session->name.simplified())
            words.removeFirst();
        words.removeAll(QString {});
        post(id, event["runtimeIncarnationId"_L1].toString(), words.join(u" · "_s), event);
    });
    connect(&driver, &DesktopNotificationDriver::activated, this, [this](const QString& id, const QString& activationToken) {
        withdraw(id);
        emit sessionRequested(id, activationToken);
    });
    connect(&driver, &DesktopNotificationDriver::closed, this, [this](const QString& id) { m_shown.remove(id); });
    connect(&sessions, &SessionCatalogModel::authoritativeSnapshotApplied, this, &SessionNotifications::prune);
    connect(&sessions, &SessionCatalogModel::attentionChanged, this, &SessionNotifications::prune);
}

void SessionNotifications::setNotifies(bool notifies)
{
    m_notifies = notifies;
    if (notifies)
        return;
    for (const auto& id : m_shown.keys())
        withdraw(id);
}

void SessionNotifications::post(const QString& sessionId, const QString& run, const QString& body, const QJsonObject& event)
{
    const auto cue = event["cue"_L1].toString();
    if (!m_notifies || !stands(sessionId, run))
        return;
    m_shown.insert(sessionId, run);
    m_driver.post({ .sessionId = sessionId, .title = m_sessions.session(sessionId)->name.simplified().left(160),
        .body = body.simplified().left(320),
        .cue = cue == "sound"_L1 ? NotificationCue::Sound
            : cue == "banner"_L1 ? NotificationCue::Banner
                                 : NotificationCue::List });
}

void SessionNotifications::withdraw(const QString& sessionId)
{
    m_shown.remove(sessionId);
    m_driver.withdraw(sessionId);
}

void SessionNotifications::prune()
{
    const auto shown = m_shown;
    for (const auto& [id, run] : shown.asKeyValueRange()) {
        if (!stands(id, run))
            withdraw(id);
    }
}

bool SessionNotifications::stands(const QString& sessionId, const QString& run) const
{
    const auto* session = m_sessions.session(sessionId);
    if (!m_sessions.hasAuthoritativeSnapshot() || !session || !m_sessions.attention().contains(sessionId))
        return false;
    return run.isEmpty() ? !session->waiting.isEmpty() : session->local() && session->incarnationId == run;
}

}
