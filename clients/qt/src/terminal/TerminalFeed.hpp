#pragma once

#include "runtime/RuntimeBridge.hpp"
#include "terminal/GhosttyTerminalKernel.hpp"

#include <QString>

#include <cstdint>
#include <functional>
#include <mutex>
#include <optional>

namespace kodosi {

/// The terminal of one view. The runtime's threads write into its kernel, and the view takes from here what is new.
class TerminalFeed final : public TerminalSink {
public:
    struct News {
        /// Why the view cannot follow its terminal any further.
        std::optional<QString> failure;
        GhosttyTerminalKernel::Frame frame;
        /// There is new output. The view makes the frame of it when it shows.
        bool output = false;
        TerminalClipboardOperations clipboard;
        std::optional<std::int32_t> connected;
        /// The request for a size that the terminal did not take.
        QString refusedSize;
        /// The terminal is over, for this reason.
        std::optional<QString> closed;
    };

    /// Something new wakes the view, on a thread of the runtime.
    TerminalFeed(const TerminalKernelSettings& settings, std::function<void()> wake);

    GhosttyTerminalKernel kernel;

    /// A view that is out of sight leaves the output and the frame here.
    [[nodiscard]] News take(bool withFrame);
    /// The view is gone. Nothing wakes it any more.
    void leave();

    [[nodiscard]] bool restore(const Checkpoint& checkpoint) noexcept override;
    void data(QByteArrayView bytes) noexcept override;
    void control(QByteArrayView json) noexcept override;
    void connected(std::int32_t result) noexcept override;

private:
    bool show(GhosttyTerminalKernel::Result made);
    /// The caller holds the mutex.
    void wake();

    std::mutex m_mutex;
    News m_news;
    bool m_woken = false;
    std::function<void()> m_wake;
};

}
