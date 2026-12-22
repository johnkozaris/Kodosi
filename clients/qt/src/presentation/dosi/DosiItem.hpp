#pragma once

#include <QJsonValue>
#include <QVariantList>
#include <QVariantMap>

namespace kodosi::dosi {
inline QVariantMap bodyOf(const QVariant& item)
{
    return item.toMap().value(QStringLiteral("body")).toMap();
}

inline QString kindOf(const QVariant& item)
{
    return bodyOf(item).value(QStringLiteral("kind")).toString();
}

inline QString turnOf(const QVariant& item)
{
    return item.toMap().value(QStringLiteral("turn")).toString();
}

inline QString idOf(const QVariant& item)
{
    return item.toMap().value(QStringLiteral("id")).toString();
}

inline bool openQuestion(const QVariantMap& content)
{
    return content.value(QStringLiteral("kind")).toString() == QStringLiteral("question")
        && content.value(QStringLiteral("answer")).isNull();
}

// The one entry that a step names by its ID, the end of its ID, or its name.
inline QVariantMap referredEntry(const QVariantList& entries, const QString& reference)
{
    if (reference.isEmpty())
        return {};
    QList<QVariantMap> exact;
    QList<QVariantMap> named;
    for (const auto& value : entries) {
        const auto entry = value.toMap();
        const auto id = entry.value(QStringLiteral("id")).toString();
        const auto name = entry.value(QStringLiteral("name")).toString();
        if (id == reference || name == reference)
            exact.append(entry);
        else if ((reference.size() >= 4 && id.endsWith(reference)) || name.compare(reference, Qt::CaseInsensitive) == 0)
            named.append(entry);
    }
    const auto& found = exact.isEmpty() ? named : exact;
    return found.size() == 1 ? found.first() : QVariantMap {};
}

inline QJsonValue optional(const QString& value)
{
    return value.isEmpty() ? QJsonValue(QJsonValue::Null) : QJsonValue(value);
}
}
