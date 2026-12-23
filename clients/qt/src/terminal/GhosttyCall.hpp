#pragma once

#include "terminal/GhosttyTerminalKernel.hpp"

#include <ghostty/vt.h>

#include <algorithm>
#include <array>
#include <expected>
#include <initializer_list>
#include <memory>
#include <type_traits>
#include <utility>

namespace kodosi {

template <typename Handle, void (*Free)(Handle)>
struct GhosttyDeleter {
    void operator()(Handle handle) const noexcept { Free(handle); }
};

template <typename Handle, void (*Free)(Handle)>
using GhosttyHandle = std::unique_ptr<std::remove_pointer_t<Handle>, GhosttyDeleter<Handle, Free>>;

inline std::unexpected<GhosttyTerminalKernel::Failure> refused(GhosttyTerminalKernel::Failure::Code code, QString message)
{
    return std::unexpected(GhosttyTerminalKernel::Failure { code, std::move(message) });
}

inline std::unexpected<GhosttyTerminalKernel::Failure> ghosttyFailed(QStringView operation, GhosttyResult result)
{
    return refused(GhosttyTerminalKernel::Failure::Code::GhosttyRejected,
        QStringLiteral("%1 failed with Ghostty result %2.").arg(operation, QString::number(result)));
}

/// Takes one step after the other, and stops at the first that Ghostty refuses.
GhosttyResult inOrder(auto... steps)
{
    auto result = GHOSTTY_SUCCESS;
    static_cast<void>((((result = steps()) == GHOSTTY_SUCCESS) && ...));
    return result;
}

/// Reads or sets one thing after the other, and stops at the first that Ghostty refuses.
template <typename Handle, typename Key, typename Value>
GhosttyResult each(GhosttyResult (*call)(Handle, Key, Value), std::type_identity_t<Handle> handle,
    std::initializer_list<std::pair<std::type_identity_t<Key>, std::type_identity_t<Value>>> list)
{
    auto result = GHOSTTY_SUCCESS;
    for (const auto& [key, value] : list) {
        if (result == GHOSTTY_SUCCESS)
            result = call(handle, key, value);
    }
    return result;
}

/// Ghostty writes into a small buffer. When that is not enough, it says how much it needs.
std::expected<QByteArray, GhosttyTerminalKernel::Failure> bytesOf(
    QStringView operation, std::size_t limit, auto write, auto... args)
{
    std::array<std::uint8_t, 64> buffer;
    std::size_t written = 0;
    auto result = write(args..., buffer.data(), buffer.size(), &written);
    if (result == GHOSTTY_SUCCESS && written <= std::min(buffer.size(), limit))
        return QByteArray(reinterpret_cast<const char*>(buffer.data()), static_cast<qsizetype>(written));
    if (result != GHOSTTY_OUT_OF_SPACE || written > limit)
        return ghosttyFailed(operation, result);
    QByteArray bytes(static_cast<qsizetype>(written), Qt::Uninitialized);
    result = write(args..., reinterpret_cast<std::uint8_t*>(bytes.data()), written, &written);
    if (result != GHOSTTY_SUCCESS || written > static_cast<std::size_t>(bytes.size()))
        return ghosttyFailed(operation, result);
    bytes.resize(static_cast<qsizetype>(written));
    return bytes;
}

}
