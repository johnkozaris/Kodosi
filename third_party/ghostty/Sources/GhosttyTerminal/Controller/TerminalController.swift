import Foundation
import GhosttyKit
import Synchronization

@MainActor
public final class TerminalController {
    public static let shared = TerminalController()
    private static let initializeRuntime: Void = {
        ghostty_init(0, CommandLine.unsafeArgv)
    }()

    private(set) var app: ghostty_app_t?
    let config: GhosttyConfig?
    var retainedBridges: [TerminalCallbackBridge] = []
    private nonisolated let tickScheduled = Atomic(false)

    public init(configuration: TerminalConfiguration = .default) {
        _ = Self.initializeRuntime
        config = GhosttyConfig(configuration.rendered) ?? GhosttyConfig(TerminalConfiguration.default.rendered)
        guard let config else { return }
        let userdata = Unmanaged.passUnretained(self).toOpaque()

        var runtimeConfig = ghostty_runtime_config_s(
            userdata: userdata,
            supports_selection_clipboard: false,
            wakeup_cb: terminalControllerWakeupCallback,
            action_cb: terminalControllerActionCallback,
            read_clipboard_cb: terminalControllerReadClipboardCallback,
            confirm_read_clipboard_cb: terminalControllerConfirmReadClipboardCallback,
            write_clipboard_cb: terminalControllerWriteClipboardCallback,
            close_surface_cb: terminalControllerCloseSurfaceCallback
        )

        app = ghostty_app_new(&runtimeConfig, config.rawValue)
    }

    nonisolated func requestTick() {
        guard !tickScheduled.exchange(true, ordering: .acquiringAndReleasing) else { return }
        DispatchQueue.main.async { [self] in
            // Producers that refill the mailbox during this tick need another turn.
            tickScheduled.store(false, ordering: .releasing)
            tick()
        }
    }

    public func tick() {
        guard let app else { return }
        ghostty_app_tick(app)
    }

    isolated deinit {
        if let app {
            ghostty_app_free(app)
        }
    }
}
