import KodosiBridge
import KodosiDesign
import SwiftUI

/// Whether your other devices may see and control this Mac, as the host says it, and the change you asked for.
@MainActor @Observable
final class ScreenSharingChoice {
    private(set) var sharing: ScreenSharing?
    private(set) var turning: Bool?
    private(set) var problem: String?
    /// Counts the questions to the host. Only the answer to the last one counts.
    private var asked = 0

    var allowed: Bool {
        turning ?? sharing?.allowed ?? false
    }

    func refresh(from sink: CommandSink) async {
        if turning == nil { await ask { try await sink.screenSharing() } }
    }

    func allow(_ allowed: Bool, through sink: CommandSink) {
        guard turning == nil else { return }
        turning = allowed
        Task {
            await ask { try await sink.shareScreen(allowed) }
            turning = nil
        }
    }

    private func ask(_ question: () async throws -> ScreenSharing) async {
        asked += 1
        let mine = asked
        do {
            let answer = try await question()
            guard !Task.isCancelled, mine == asked else { return }
            sharing = answer
            problem = nil
        } catch {
            if !Task.isCancelled, mine == asked { problem = error.localizedDescription }
        }
    }
}

struct ScreenSharingRow: View {
    @Environment(AppDependencies.self) private var deps
    let choice: ScreenSharingChoice
    let recording: Bool?
    let control: Bool?

    private var note: String {
        guard choice.allowed, let recording, let control else {
            return String(localized: "Your phone and other computers can show this Mac's screen on the canvas.")
        }
        if !recording {
            return String(localized: "Allow Screen & System Audio Recording below. If macOS offers to quit Kodosi, choose Later.")
        }
        if !control {
            return String(localized: "To control this Mac, allow \(ThisMacSettings.deviceControl) below.")
        }
        return String(localized: "The menu bar shows who is watching, with a button to stop.")
    }

    var body: some View {
        if choice.sharing?.available == true {
            SwitchRow(String(localized: "Let my other devices see and control this Mac"), subtitle: note,
                      symbol: .display, tint: TileTint.blue, isOn: Binding { choice.allowed } set: { choice.allow($0, through: deps.commands) })
                .accessibilityIdentifier("settings.screen.share")
                .disabled(choice.turning != nil)
        }
    }
}
