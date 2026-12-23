#pragma once

#include "runtime/RuntimeBridge.hpp"
#include "terminal/TerminalInbox.hpp"

#include <functional>
#include <memory>
#include <optional>

namespace kodosi {

struct TerminalSurfaceIdentity {
    TerminalSubscription subscription;
    std::uint64_t surfaceGeneration;
};

/// Gives what the runtime sends for a terminal to every view that shows it.
class TerminalSessionRegistry final : public TerminalEventSink {
public:
    using Listener = std::function<void(TerminalEvent)>;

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
