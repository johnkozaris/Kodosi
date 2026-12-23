#pragma once

#include <QByteArray>
#include <QJsonObject>
#include <QString>

#include <cstdint>
#include <expected>

namespace kodosi {

/// The bytes of a runtime call that writes its answer into a buffer and returns the answer's length.
/// An answer longer than the first buffer is asked for again, into a buffer of that length.
/// A failed call gives its code.
template <typename Ask>
[[nodiscard]] std::expected<QByteArray, std::int64_t> runtimeAnswer(Ask&& ask, qsizetype first = 4096)
{
    QByteArray out(first, Qt::Uninitialized);
    const auto read = [&] { return ask(reinterpret_cast<std::uint8_t*>(out.data()), static_cast<std::uintptr_t>(out.size())); };
    auto length = read();
    if (length > out.size()) {
        out.resize(static_cast<qsizetype>(length));
        length = read();
    }
    if (length < 0 || length > out.size())
        return std::unexpected(length);
    out.truncate(static_cast<qsizetype>(length));
    return out;
}

/// A byte array as a runtime call takes it: its bytes, then its length.
[[nodiscard]] inline const std::uint8_t* runtimeBytes(const QByteArray& bytes)
{
    return reinterpret_cast<const std::uint8_t*>(bytes.constData());
}
[[nodiscard]] inline std::uintptr_t runtimeSize(const QByteArray& bytes)
{
    return static_cast<std::uintptr_t>(bytes.size());
}

/// Takes one action on a state whose rule the runtime owns, and gives what the runtime says of it. Empty when it could not.
using RuntimeStep = std::int64_t (*)(
    const std::uint8_t*, std::uintptr_t, const std::uint8_t*, std::uintptr_t, std::uint8_t*, std::uintptr_t);
[[nodiscard]] QJsonObject runtimeStep(RuntimeStep step, const QJsonObject& state, const QJsonObject& action);

}
