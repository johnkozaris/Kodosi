import Foundation
import GhosttyKit
import Synchronization

@MainActor
public final class TerminalController {
    public static let shared = TerminalController()
    private static let initializeRuntime: Void = {
        ghostty_init(0, CommandLine.unsafeArgv)
    }()

    private var app: ghostty_app_t?
    private let config: GhosttyConfig?
    private weak var latestConfig: GhosttyConfig?
    private(set) var retainedBridges: [TerminalCallbackBridge] = []
    private nonisolated let tickScheduled = Atomic(false)

    public init(configuration: TerminalConfiguration = TerminalConfiguration {
        $0.set("cursor-style", "block")
        $0.set("cursor-style-blink", true)
        $0.set("font-size", 14)
        $0.set("font-thicken", true)
        $0.set("copy-on-select", "none")
    }) {
        _ = Self.initializeRuntime
        config = GhosttyConfig(configuration.rendered)
        guard let config else { return }
        var runtimeConfig = ghostty_runtime_config_s(
            userdata: Unmanaged.passUnretained(self).toOpaque(),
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

    isolated deinit {
        if let app {
            ghostty_app_free(app)
        }
    }

    nonisolated func requestTick() {
        guard !tickScheduled.exchange(true, ordering: .acquiringAndReleasing) else { return }
        DispatchQueue.main.async { [self] in
            // Producers that refill the mailbox during this tick need another turn.
            tickScheduled.store(false, ordering: .releasing)
            tick()
        }
    }

    func tick() {
        if let app { ghostty_app_tick(app) }
    }

    func createSurface(
        bridge: TerminalCallbackBridge,
        options: TerminalSurfaceOptions,
        platformSetup: (inout ghostty_surface_config_s) -> Void
    ) -> ghostty_surface_t? {
        guard let app, let config = config(with: options.configuration) else { return nil }

        var surfaceConfig = ghostty_surface_config_new()
        surfaceConfig.userdata = Unmanaged.passUnretained(bridge).toOpaque()
        surfaceConfig.context = GHOSTTY_SURFACE_CONTEXT_WINDOW
        surfaceConfig.backend = GHOSTTY_SURFACE_IO_BACKEND_HOST_MANAGED
        surfaceConfig.receive_userdata = surfaceConfig.userdata
        surfaceConfig.receive_buffer = InMemoryTerminalSession.receiveBufferCallback
        surfaceConfig.config = config.rawValue
        platformSetup(&surfaceConfig)
        guard let surface = ghostty_surface_new(app, &surfaceConfig) else { return nil }
        bridge.config = config
        bridge.attach(surface, to: options.session)
        retainedBridges.append(bridge)
        return surface
    }

    /// Whether the surface has these settings now.
    func updateSurface(
        _ surface: ghostty_surface_t,
        bridge: TerminalCallbackBridge,
        configuration: TerminalConfiguration
    ) -> Bool {
        guard let config = config(with: configuration) else { return false }
        if config !== bridge.config {
            ghostty_surface_update_config(surface, config.rawValue)
            bridge.config = config
        }
        return true
    }

    func remove(_ bridge: TerminalCallbackBridge) {
        retainedBridges.removeAll { $0 === bridge }
        bridge.config = nil
    }

    /// The app's settings with a surface's own after them. Surfaces that look the same share them.
    private func config(with own: TerminalConfiguration) -> GhosttyConfig? {
        guard let config, !own.isEmpty else { return config }
        let contents = config.contents + "\n" + own.rendered
        if let latestConfig, latestConfig.contents == contents { return latestConfig }
        let read = GhosttyConfig(contents)
        latestConfig = read
        return read
    }
}
