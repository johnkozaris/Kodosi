#pragma once

#include <QJsonArray>
#include <QJsonObject>
#include <QVariantList>
#include <QVariantMap>

namespace kodosi {
class ChatTranscript;
}

/// What stands below the thread of a conversation: the question of the agent, and what is known about the agent.
namespace kodosi::dock {

[[nodiscard]] QVariantMap ask(const QJsonObject& ask, ChatTranscript& thread);
[[nodiscard]] QVariantMap facts(const QJsonObject& facts);
/// The engine leaves out what is empty. The view needs every field.
[[nodiscard]] QVariantList entries(const QJsonArray& list, const QVariantMap& empty);

}
