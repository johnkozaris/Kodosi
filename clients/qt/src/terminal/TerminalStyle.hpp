#pragma once

#include <cstddef>

namespace kodosi {

enum class TerminalCursorStyle {
    Bar,
    Block,
    Underline,
    HollowBlock,
};

enum class TerminalLook {
    Dark,
    Light,
};

struct TerminalKernelSettings {
    TerminalCursorStyle cursorStyle = TerminalCursorStyle::Block;
    bool cursorBlink = false;
    std::size_t scrollbackLines = 10'000;
    TerminalLook look = TerminalLook::Dark;

    bool operator==(const TerminalKernelSettings&) const = default;
};

}
