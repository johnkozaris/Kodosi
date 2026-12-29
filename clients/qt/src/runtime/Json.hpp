#pragma once

#include <QByteArray>
#include <QJsonValue>

namespace kodosi {

[[nodiscard]] inline QByteArray jsonBytes(const QJsonValue& value)
{
    return value.toJson(QJsonValue::JsonFormat::Compact);
}

}
