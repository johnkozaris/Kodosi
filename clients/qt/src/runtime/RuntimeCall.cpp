#include "runtime/RuntimeCall.hpp"

#include <QDebug>
#include <QJsonDocument>

using namespace Qt::StringLiterals;

namespace kodosi {

QJsonObject runtimeStep(RuntimeStep step, const QJsonObject& state, const QJsonObject& action)
{
    const auto before = QJsonDocument(state).toJson(QJsonDocument::Compact);
    const auto asked = QJsonDocument(action).toJson(QJsonDocument::Compact);
    const auto answer = runtimeAnswer(
        [&](std::uint8_t* out, std::uintptr_t capacity) {
            return step(runtimeBytes(before), runtimeSize(before), runtimeBytes(asked), runtimeSize(asked), out, capacity);
        },
        16384);
    if (!answer) {
        qWarning().noquote() << u"the runtime could not take the step %1: error %2"_s.arg(action["type"_L1].toString()).arg(answer.error());
        return {};
    }
    return QJsonDocument::fromJson(*answer).object();
}

}
