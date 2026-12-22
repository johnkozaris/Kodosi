#pragma once

#include "terminal/GhosttyTerminalKernel.hpp"

#include <ghostty/vt.h>

#include <array>
#include <expected>
#include <utility>

namespace kodosi {

inline std::unexpected<GhosttyTerminalKernel::Failure> refused(const GhosttyTerminalKernel::Failure::Code code, QString message)
{
    return std::unexpected(GhosttyTerminalKernel::Failure {code, std::move(message)});
}

inline std::unexpected<GhosttyTerminalKernel::Failure> ghosttyFailed(const QStringView operation, const GhosttyResult result)
{
    return refused(
        GhosttyTerminalKernel::Failure::Code::GhosttyRejected,
        QStringLiteral("%1 failed with Ghostty result %2.").arg(operation, QString::number(result)));
}

/// Ghostty writes into a small buffer. When that is not enough, it says how much it needs.
std::expected<QByteArray, GhosttyTerminalKernel::Failure> bytesOf(
    const QStringView operation,
    const std::size_t limit,
    auto write,
    auto... args)
{
    std::array<std::uint8_t, 64> buffer;
    std::size_t written = 0;
    auto result = write(args..., buffer.data(), buffer.size(), &written);
    if (result == GHOSTTY_SUCCESS && written <= buffer.size() && written <= limit) {
        return QByteArray(reinterpret_cast<const char*>(buffer.data()), static_cast<qsizetype>(written));
    }
    if (result != GHOSTTY_OUT_OF_SPACE || written > limit || !std::in_range<qsizetype>(written)) {
        return ghosttyFailed(operation, result);
    }

    const auto required = written;
    QByteArray bytes(static_cast<qsizetype>(required), Qt::Uninitialized);
    result = write(args..., reinterpret_cast<std::uint8_t*>(bytes.data()), required, &written);
    if (result != GHOSTTY_SUCCESS || written > required) {
        return ghosttyFailed(operation, result);
    }
    bytes.resize(static_cast<qsizetype>(written));
    return bytes;
}

}
