#pragma once

#include <QJsonArray>
#include <QJsonObject>
#include <QList>
#include <QString>

#include <optional>

namespace kodosi {

namespace chat {
inline QString text(const QJsonObject& object, const char* key)
{
    return object.value(QLatin1StringView(key)).toString();
}

inline QJsonObject body(const QJsonObject& item)
{
    return item.value(QLatin1StringView("body")).toObject();
}

inline QString kindOf(const QJsonObject& item)
{
    return text(body(item), "kind");
}

inline QJsonObject toolOf(const QJsonObject& item)
{
    return body(item).value(QLatin1StringView("tool")).toObject();
}

inline QJsonObject detailOf(const QJsonObject& tool)
{
    return tool.value(QLatin1StringView("detail")).toObject();
}

/// The words of an item. A plan has its own below the tool.
inline QString wordsOf(const QJsonObject& item)
{
    return text(kindOf(item) == QLatin1StringView("tool") ? detailOf(toolOf(item)) : body(item), "text");
}
}

/// A conversation as its host knows it. It comes as a whole once, and then change by change.
struct ChatSnapshot {
    QString destination;
    qint64 revision = 0;
    QString state;
    QJsonObject now;
    QJsonObject facts;
    QList<QJsonObject> items;
    /// How the items stand below each other.
    QJsonArray rows;
    QJsonArray asks;
    QJsonArray queued;
    QJsonArray tasks;
    QJsonArray helpers;
    QJsonArray commands;
    QJsonArray settings;
    QJsonArray peers;

    /// Nothing when this app cannot read it.
    [[nodiscard]] static std::optional<ChatSnapshot> read(const QJsonObject& value);
    /// Takes the next update. False when this app cannot read it, and then only a new snapshot helps.
    [[nodiscard]] bool take(const QJsonObject& update);
    [[nodiscard]] QJsonObject* lastItem(const QString& id);

private:
    [[nodiscard]] bool apply(const QJsonObject& change);
    [[nodiscard]] bool applyText(const QJsonObject& change);
};

}
