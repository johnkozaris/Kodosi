#pragma once

#include "runtime/RuntimeBridge.hpp"
#include "terminal/GhosttyTerminalKernel.hpp"

#include <functional>
#include <memory>
#include <optional>

namespace kodosi {

struct TerminalFocusOutcome {
    bool applied;
    QString requestId;
    QString reason;
};

struct TerminalResizeOutcome {
    bool applied;
    QString requestId;
};

struct TerminalSurfaceIdentity {
    TerminalSubscription subscription;
    std::uint64_t surfaceGeneration;
};

class TerminalSessionRegistry final : public TerminalEventSink {
public:
    struct Listener {
        std::function<void(GhosttyTerminalKernel::Frame)> frameChanged;
        std::function<void()> outputChanged;
        std::function<void(GhosttyTerminalKernel::Failure)> failed;
        std::function<void(std::int32_t)> connectionCompleted;
        std::function<void(TerminalFocusOutcome)> focusCompleted;
        std::function<void(TerminalResizeOutcome)> resizeCompleted;
        std::function<void(QString)> closed;
        std::function<void(TerminalClipboardOperations)> clipboard;
    };

    struct SurfaceRegistration {
        /// The registry writes what the runtime sends. The surface asks for everything else itself.
        std::shared_ptr<GhosttyTerminalKernel> kernel;
        bool requiresConnection;
        bool requiresRefresh;
    };

    TerminalSessionRegistry();
    ~TerminalSessionRegistry() override;

    TerminalSessionRegistry(const TerminalSessionRegistry&) = delete;
    TerminalSessionRegistry& operator=(const TerminalSessionRegistry&) = delete;

    [[nodiscard]] std::optional<SurfaceRegistration> registerSurface(
        const TerminalSurfaceIdentity& identity,
        Listener listener,
        TerminalKernelSettings settings = {});
    /// Answers whether this was the last surface of its subscription.
    [[nodiscard]] bool unregisterSurface(const TerminalSurfaceIdentity& identity);

    void receiveData(TerminalData data) noexcept override;
    void receiveControl(TerminalControl control) noexcept override;
    void receiveConnectResult(TerminalConnectResult result) noexcept override;
    [[nodiscard]] bool installCheckpoint(
        TerminalCheckpoint checkpoint) noexcept override;

private:
    class Impl;
    std::unique_ptr<Impl> m_impl;
};

}
