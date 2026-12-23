#pragma once

#include "terminal/GhosttyTerminalKernel.hpp"

#include <cstdint>
#include <mutex>
#include <variant>
#include <vector>

namespace kodosi {

/// There is new output. A view builds its frame when it shows.
struct TerminalOutput { };
struct TerminalConnected {
    std::int32_t result;
};
struct TerminalFocusOutcome {
    bool applied;
    QString requestId;
    QString reason;
};
struct TerminalResizeOutcome {
    bool applied;
    QString requestId;
};
struct TerminalClosed {
    QString reason;
};

/// What a view hears about its terminal, on the threads of the runtime.
using TerminalEvent = std::variant<GhosttyTerminalKernel::Frame, GhosttyTerminalKernel::Failure, TerminalOutput, TerminalConnected,
    TerminalFocusOutcome, TerminalResizeOutcome, TerminalClipboardOperations, TerminalClosed>;

/// Keeps what the threads of the runtime tell a view until the view takes it.
class TerminalInbox final {
public:
    struct Contents {
        bool output = false;
        GhosttyTerminalKernel::Frame frame;
        std::vector<TerminalEvent> events;
        bool overflowed = false;
    };

    /// Whether the view has to be woken.
    [[nodiscard]] bool put(TerminalEvent event);
    /// A view that is out of sight leaves the output and the frame here.
    [[nodiscard]] Contents take(bool withFrame);

private:
    std::mutex m_mutex;
    Contents m_contents;
    bool m_woken = false;
};

}
