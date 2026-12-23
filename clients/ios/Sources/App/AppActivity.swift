import KodosiBridge
import KodosiKit
import Observation
import SwiftUI
import UIKit

/// Whether the app is in front, as the runtime hears it. In the background a talk with Dosi goes on, and the connections end after it.
@Observable
final class AppActivity {
    private(set) var scene = ScenePhase.active
    private let talk: DosiTalk
    @ObservationIgnored private let commands: CommandSink
    @ObservationIgnored private let presence = Report("app.presence")
    @ObservationIgnored private let lifecycle = Report("app.lifecycle")
    @ObservationIgnored private var background = UIBackgroundTaskIdentifier.invalid

    init(commands: CommandSink, talk: DosiTalk) {
        self.commands = commands
        self.talk = talk
    }

    var runs: Bool {
        scene != .background || talk.phase != .off
    }

    func enter(_ scene: ScenePhase) {
        self.scene = scene
        if scene == .active, talk.phase == .off { DosiTalkPresence.end() }
    }

    /// The runtime knows nothing of it any more.
    func reset() {
        presence.reset()
        lifecycle.reset()
        endBackground()
    }

    func report() {
        presence.send(scene == .background ? "away" : "kodosi", via: commands)
        if runs {
            endBackground()
            lifecycle.send("foreground", via: commands)
        } else {
            lifecycle.send("background", via: commands, prepare: { [weak self, talk] in
                self?.beginBackground()
                await talk.finished()
            }, finished: { [weak self] in self?.endBackground() })
        }
    }

    private func beginBackground() {
        guard background == .invalid else { return }
        background = UIApplication.shared.beginBackgroundTask(withName: "Kodosi connections") { [weak self] in self?.endBackground() }
    }

    private func endBackground() {
        guard background != .invalid else { return }
        UIApplication.shared.endBackgroundTask(background)
        background = .invalid
    }

    /// Says one thing until the runtime took it.
    private final class Report {
        private let operation: String
        private var reported: String?
        private var pending: String?
        private var task: Task<Void, Never>?

        init(_ operation: String) {
            self.operation = operation
        }

        func reset() {
            task?.cancel()
            task = nil
            pending = nil
            reported = nil
        }

        func send(
            _ state: String, via commands: CommandSink,
            prepare: @escaping @MainActor () async -> Void = {},
            finished: @escaping @MainActor () -> Void = {},
        ) {
            guard state != reported, state != pending else { return }
            reset()
            pending = state
            task = Task.immediate { [weak self, operation] in
                await prepare()
                var delay = Duration.milliseconds(50)
                while !Task.isCancelled, self != nil {
                    do {
                        _ = try await commands.request(operation, ["state": .string(state)])
                        guard !Task.isCancelled else { return }
                        self?.reported = state
                        break
                    } catch RuntimeError.rejected(Int32(KODOSI_FFI_BUSY)), RuntimeError.timedOut, RuntimeError.fellBehind, RuntimeError.unavailable {
                        try? await Task.sleep(for: delay)
                        delay = min(delay * 2, .seconds(2))
                    } catch {
                        break
                    }
                }
                guard !Task.isCancelled else { return }
                self?.pending = nil
                self?.task = nil
                finished()
            }
        }
    }
}
