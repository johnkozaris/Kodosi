#include "presentation/ScreenSharingModel.hpp"
#include "runtime/RuntimeBridge.hpp"

#include <QJsonDocument>
#include <QUuid>

namespace kodosi {
ScreenSharingModel::ScreenSharingModel(CommandDispatcher& commands, QObject* parent)
    : QObject(parent)
    , m_commands(commands)
{
}

void ScreenSharingModel::refresh()
{
    ask(QStringLiteral("screen.status"));
}

void ScreenSharingModel::allow(bool allowed)
{
    m_sharing.insert(QStringLiteral("allowed"), allowed);
    emit changed();
    ask(QStringLiteral("screen.allow"), { { QStringLiteral("allowed"), allowed } });
}

void ScreenSharingModel::ask(const QString& type, QJsonObject fields)
{
    const auto request = QUuid::createUuidV7().toString(QUuid::WithoutBraces);
    fields.insert(QStringLiteral("type"), type);
    fields.insert(QStringLiteral("requestId"), request);
    if (const auto sent = m_commands.send(QJsonDocument(fields).toJson(QJsonDocument::Compact)); !sent) {
        m_problem = sent.error().message;
        emit changed();
        return;
    }
    m_requests.insert(request, type);
}

void ScreenSharingModel::apply(const QJsonObject& event)
{
    const auto asked = m_requests.take(event.value(QStringLiteral("requestId")).toString());
    if (asked.isEmpty())
        return;
    if (event.value(QStringLiteral("type")).toString() == QStringLiteral("screen.error")) {
        m_problem = event.value(QStringLiteral("message")).toString();
        emit changed();
        if (asked == QStringLiteral("screen.allow"))
            refresh();
        return;
    }
    m_problem.clear();
    m_sharing = { { QStringLiteral("allowed"), event.value(QStringLiteral("allowed")).toBool() },
        { QStringLiteral("available"), event.value(QStringLiteral("available")).toBool() } };
    if (const auto access = event.value(QStringLiteral("access")); access.isObject())
        m_sharing.insert(QStringLiteral("access"), access.toObject().toVariantMap());
    emit changed();
}

void ScreenSharingModel::abandonPending(const QString& message)
{
    for (const auto& id : m_requests.keys())
        apply({ { QStringLiteral("type"), QStringLiteral("screen.error") }, { QStringLiteral("requestId"), id },
            { QStringLiteral("message"), message } });
}

void ScreenSharingModel::reset()
{
    m_requests.clear();
}
}
