#pragma once

#include "terminal/GhosttyTerminalKernel.hpp"
#include "terminal/TerminalImages.hpp"

#include <ghostty/vt.h>

#include <chrono>
#include <expected>
#include <optional>

namespace kodosi {

inline constexpr qsizetype maximumVisibleCells = 1'048'576;

struct CapturedView {
    GhosttyTerminalScrollbar scrollbar {};
    QVector<TerminalImagePlacement> images;
    std::optional<std::chrono::steady_clock::time_point> refreshAt;
    bool mouseTracking = false;
    bool mouseShiftCapture = false;
    std::optional<Qt::CursorShape> programPointer;
};

using ViewCapture = std::expected<CapturedView, GhosttyTerminalKernel::Failure>;

[[nodiscard]] ViewCapture captureView(
    GhosttyTerminal terminal,
    GhosttyRenderState renderState,
    TerminalImages& images);
[[nodiscard]] GhosttyTerminalKernel::Result buildFrame(
    GhosttyRenderState renderState,
    const CapturedView& view,
    std::uint64_t nextSequence,
    std::uint64_t viewportRevision,
    std::uint64_t displayRevision);
[[nodiscard]] GhosttyTerminalKernel::Result extractFrame(
    GhosttyTerminal terminal,
    GhosttyRenderState renderState,
    TerminalImages& images,
    std::uint64_t nextSequence,
    std::uint64_t viewportRevision,
    std::uint64_t displayRevision,
    std::optional<std::chrono::steady_clock::time_point> holdUntil = {});

}
