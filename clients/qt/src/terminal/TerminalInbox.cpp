#include "terminal/TerminalInbox.hpp"

#include <utility>

namespace kodosi {

bool TerminalInbox::put(TerminalEvent event)
{
    const std::scoped_lock lock(m_mutex);
    auto& [output, frame, events, overflowed] = m_contents;
    if (overflowed)
        return false;
    if (std::holds_alternative<TerminalOutput>(event)) {
        if (std::exchange(output, true))
            return false;
    } else if (auto* next = std::get_if<GhosttyTerminalKernel::Frame>(&event)) {
        frame = std::move(*next);
    } else if (auto* more = std::get_if<TerminalClipboardOperations>(&event);
               more && !events.empty() && std::holds_alternative<TerminalClipboardOperations>(events.back())) {
        for (auto& operation : *more)
            appendClipboardOperation(std::get<TerminalClipboardOperations>(events.back()), std::move(operation));
    } else if (events.size() < 64) {
        events.push_back(std::move(event));
    } else {
        m_contents = { .frame = {}, .events = {}, .overflowed = true };
    }
    return !std::exchange(m_woken, true);
}

TerminalInbox::Contents TerminalInbox::take(bool withFrame)
{
    const std::scoped_lock lock(m_mutex);
    m_woken = false;
    auto taken = std::exchange(m_contents, {});
    if (!withFrame) {
        m_contents.output = std::exchange(taken.output, false);
        m_contents.frame = std::exchange(taken.frame, {});
    }
    return taken;
}

}
