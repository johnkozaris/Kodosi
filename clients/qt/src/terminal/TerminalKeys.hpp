#pragma once

#include <cstdint>
#include <optional>

class QKeyEvent;

namespace kodosi {

/// A key of a keyboard with Ghostty's name for it and the character that it types alone.
struct TerminalKey {
    int name = 0;
    std::uint32_t character = 0;
};

/// Nothing for a key that Ghostty does not know. Such a key only types its text.
[[nodiscard]] std::optional<TerminalKey> terminalKey(const QKeyEvent& event);

}
