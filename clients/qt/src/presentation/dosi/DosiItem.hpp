#pragma once

#include "presentation/chat/ChatSnapshot.hpp"

namespace kodosi::dosi {
using chat::body;
using chat::kindOf;
using chat::text;

inline QString idOf(const QJsonObject& item)
{
    return text(item, "id");
}

inline QString turnOf(const QJsonObject& item)
{
    return text(item, "turn");
}

inline bool openQuestion(const QJsonObject& content)
{
    return text(content, "kind") == QLatin1StringView("question") && !content.value(QLatin1StringView("answer")).isArray();
}
}
