#pragma once

#include <QJsonObject>

namespace kodosi::chat {
inline QString text(const QJsonObject& object, const char* key)
{
    return object.value(QLatin1StringView(key)).toString();
}

inline QJsonObject body(const QJsonObject& item)
{
    return item.value(QStringLiteral("body")).toObject();
}

inline QString kindOf(const QJsonObject& item)
{
    return text(body(item), "kind");
}

inline QJsonObject toolOf(const QJsonObject& item)
{
    return body(item).value(QStringLiteral("tool")).toObject();
}

inline bool activeTool(const QJsonObject& tool)
{
    const auto state = text(tool, "state");
    return state == QStringLiteral("preparing") || state == QStringLiteral("asking") || state == QStringLiteral("running");
}

inline QString detailKind(const QJsonObject& tool)
{
    return text(tool.value(QStringLiteral("detail")).toObject(), "kind");
}
}
