import KodosiBridge
import KodosiDesign
import SwiftUI

/// Whether your other devices may see and control this Mac, as the host says it, and the change you asked for.
@MainActor @Observable
final class ScreenSharingChoice {
    private(set) var sharing: ScreenSharing?
    private(set) var turning: Bool?
    private(set) var problem: String?
    private var writes = 0

    var allowed: Bool {
        turning ?? sharing?.allowed ?? false
    }

    func refresh(from sink: CommandSink) async {
        guard turning == nil else { return }
        let started = writes
        do {
            let updated = try await sink.screenSharing()
            guard !Task.isCancelled, turning == nil, writes == started else { return }
            sharing = updated
            problem = nil
        } catch {
            guard !Task.isCancelled, turning == nil, writes == started else { return }
            problem = error.localizedDescription
        }
    }

    func allow(_ allowed: Bool, through sink: CommandSink) {
        guard turning == nil else { return }
        writes += 1
        turning = allowed
        Task {
            defer { turning = nil }
            do {
                sharing = try await sink.shareScreen(allowed)
                problem = nil
            } catch {
                problem = error.localizedDescription
            }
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
                      isOn: Binding { choice.allowed } set: { choice.allow($0, through: deps.commandSink) })
                .accessibilityIdentifier("settings.screen.share")
                .disabled(choice.turning != nil)
        }
    }
}
