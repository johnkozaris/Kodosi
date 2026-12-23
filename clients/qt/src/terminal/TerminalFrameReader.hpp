#pragma once

#include "terminal/GhosttyTerminalKernel.hpp"
#include "terminal/TerminalImages.hpp"

#include <ghostty/vt.h>

#include <chrono>
#include <expected>
#include <memory>
#include <optional>

namespace kodosi {

inline constexpr qsizetype maximumVisibleCells = 1'048'576;

using FrameRead = std::expected<std::shared_ptr<TerminalFrame>, GhosttyTerminalKernel::Failure>;

/// Keeps in the render state what the terminal shows now, and begins its frame with everything but the cells.
[[nodiscard]] FrameRead beginFrame(GhosttyTerminal terminal, GhosttyRenderState renderState, TerminalImages& images,
    std::optional<std::chrono::steady_clock::time_point> holdUntil);
/// Reads the cells that the render state keeps.
[[nodiscard]] FrameRead readCells(GhosttyRenderState renderState, std::shared_ptr<TerminalFrame> frame);

}
