#include "presentation/ProviderQueries.hpp"
#include "runtime/RuntimeBridge.hpp"

#include <QJsonDocument>
#include <QUuid>

#include <algorithm>
#include <utility>

namespace kodosi {
ProviderQueries::ProviderQueries(CommandDispatcher& commands, QObject* parent)
    : QObject(parent)
    , m_commands(commands)
{
}

void ProviderQueries::request(const QString& operation, const QString& provider, const QString& directory,
    QJsonObject fields, Receiver receive)
{
    const auto id = QUuid::createUuidV7().toString(QUuid::WithoutBraces);
    fields.insert(QStringLiteral("type"), operation);
    fields.insert(QStringLiteral("requestId"), id);
    fields.insert(QStringLiteral("provider"), provider);
    if (!directory.isEmpty())
        fields.insert(QStringLiteral("workingDirectory"), directory);

    // Replacing a preview must leave an in-flight conversation listing alone.
    m_pending.removeIf([&](const Pending& query) { return query.operation == operation; });
    m_pending.append({ operation, id, std::move(receive) });
    m_error.clear();
    const auto sent = m_commands.send(QJsonDocument(fields).toJson(QJsonDocument::Compact));
    if (!sent && m_pending.removeIf([&](const Pending& query) { return query.id == id; }))
        m_error = sent.error().message;
    emit statusChanged();
}

void ProviderQueries::apply(const QJsonObject& event)
{
    const auto type = event.value(QStringLiteral("type")).toString();
    if (type != QStringLiteral("provider.result") && type != QStringLiteral("provider.error"))
        return;
    const auto id = event.value(QStringLiteral("requestId")).toString();
    const auto it = std::ranges::find(m_pending, id, &Pending::id);
    if (it == m_pending.end())
        return;

    const auto query = m_pending.takeAt(it - m_pending.begin());
    if (type == QStringLiteral("provider.error"))
        m_error = event.value(QStringLiteral("message")).toString();
    else if (event.value(QStringLiteral("operation")).toString() == query.operation)
        query.receive(event.value(QStringLiteral("result")).toObject());
    else
        query.receive({});
    emit statusChanged();
}

void ProviderQueries::abandonPending(const QString& message)
{
    if (!busy())
        return;
    m_pending.clear();
    m_error = message;
    emit statusChanged();
}

void ProviderQueries::clearQueries()
{
    m_pending.clear();
    m_error.clear();
}
}
