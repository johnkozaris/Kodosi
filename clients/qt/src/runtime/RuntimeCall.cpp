#include "runtime/RuntimeCall.hpp"
#include "runtime/Json.hpp"

#include <QDebug>

using namespace Qt::StringLiterals;

namespace kodosi {

QJsonObject runtimeStep(RuntimeStep step, const QJsonObject& state, const QJsonObject& action)
{
    const auto before = jsonBytes(state);
    const auto asked = jsonBytes(action);
    const auto answer = runtimeAnswer(
        [&](std::uint8_t* out, std::uintptr_t capacity) {
            return step(runtimeBytes(before), runtimeSize(before), runtimeBytes(asked), runtimeSize(asked), out, capacity);
        },
        16384);
    if (!answer) {
        qWarning().noquote() << u"the runtime could not take the step %1: error %2"_s.arg(action["type"_L1].toString()).arg(answer.error());
        return {};
    }
    return QJsonValue::fromJson(*answer).toObject();
}

}
