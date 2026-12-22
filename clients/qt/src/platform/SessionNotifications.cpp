#include "platform/SessionNotifications.hpp"

#include "platform/NotificationText.hpp"
#include "presentation/SessionCatalogModel.hpp"
#include "runtime/CommandSink.hpp"

#include <optional>

using namespace Qt::StringLiterals;

namespace kodosi {
namespace {

const auto keyPrefix = u"terminal:"_s;

std::optional<NotificationCue> cueOf(const QString& cue)
{
    if (cue == "sound"_L1)
        return NotificationCue::Sound;
    if (cue == "banner"_L1)
        return NotificationCue::Banner;
    if (cue == "list"_L1)
        return NotificationCue::List;
    return std::nullopt;
}

}

SessionNotifications::SessionNotifications(CommandSink& commands, SessionCatalogModel& sessions, DesktopNotificationDriver& driver)
    : m_sessions(sessions)
    , m_driver(driver)
{
    commands.hear("term.attention"_L1, this, [this](const QJsonObject& event) {
        const auto id = event["sessionId"_L1].toString();
        if (const auto* session = m_sessions.session(id))
            post({ .sessionId = id, .runtimeIncarnationId = session->incarnationId, .origin = Origin::Mark },
                notificationPlainText(session->attentionText, 240), event);
    });
    commands.hear("term.notification"_L1, this, [this](const QJsonObject& event) {
        const auto id = event["sessionId"_L1].toString();
        const auto* session = m_sessions.session(id);
        auto heading = notificationPlainText(event["title"_L1].toString(), 160);
        if (session && heading == notificationPlainText(session->name, 160))
            heading.clear();
        const auto text = notificationPlainText(event["body"_L1].toString(), 240);
        post({ .sessionId = id, .runtimeIncarnationId = event["runtimeIncarnationId"_L1].toString(), .origin = Origin::Program },
            heading.isEmpty() || text.isEmpty() ? heading + text : heading + u" · "_s + text, event);
    });
    connect(&driver, &DesktopNotificationDriver::activated, this, [this](const QString& key, const QString& activationToken) {
        const auto id = m_contexts.value(key).sessionId;
        if (id.isEmpty())
            return;
        remove(key);
        emit sessionRequested(id, activationToken);
    });
    connect(&driver, &DesktopNotificationDriver::notificationClosed, this, [this](const QString& key) { m_contexts.remove(key); });
    connect(&sessions, &SessionCatalogModel::authoritativeSnapshotApplied, this, &SessionNotifications::prune);
    connect(&sessions, &SessionCatalogModel::attentionChanged, this, &SessionNotifications::prune);
}

void SessionNotifications::setNotifies(bool notifies)
{
    m_notifies = notifies;
    if (notifies)
        return;
    for (const auto& key : m_contexts.keys())
        remove(key);
}

void SessionNotifications::post(const Context& context, const QString& body, const QJsonObject& event)
{
    const auto cue = cueOf(event["cue"_L1].toString());
    if (!m_notifies || !cue || !current(context))
        return;
    const auto* session = m_sessions.session(context.sessionId);
    const auto key = keyPrefix + context.sessionId;
    m_contexts.insert(key, context);
    m_driver.post({ .key = key, .title = notificationPlainText(session->name, 160), .body = body, .sessionId = context.sessionId,
        .computer = session->hostDeviceId, .cue = *cue });
}

void SessionNotifications::remove(const QString& key)
{
    m_contexts.remove(key);
    m_driver.withdraw(key);
}

void SessionNotifications::prune()
{
    const auto contexts = m_contexts;
    for (const auto& [key, context] : contexts.asKeyValueRange()) {
        if (!current(context))
            remove(key);
    }
}

bool SessionNotifications::current(const Context& context) const
{
    const auto* session = m_sessions.session(context.sessionId);
    if (!m_sessions.hasAuthoritativeSnapshot() || !session || !m_sessions.attention().contains(context.sessionId))
        return false;
    if (context.origin == Origin::Mark)
        return !session->waiting.isEmpty();
    return session->local() && session->incarnationId == context.runtimeIncarnationId;
}

}
