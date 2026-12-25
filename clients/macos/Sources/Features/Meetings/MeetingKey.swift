import KodosiBridge
import KodosiDesign
import SwiftUI

/// Starts a meeting's recording for a session's agent, or for Dosi when it has no target, and stops the one
/// that runs. The picker opens upward: every place of the key is at the foot of the window.
struct MeetingKey: View {
    /// A square with the waveform, or a key of the chat's message bar that carries its name while the bar has
    /// room.
    enum Face: Equatable {
        case square(CGFloat)
        case bar(named: Bool)

        /// The picker opens over the key: the bar's key stands at the bar's start, a square at an end.
        var side: HorizontalAlignment {
            if case .bar = self { .leading } else { .trailing }
        }
    }

    @Environment(AppDependencies.self) private var deps
    @Environment(\.theme) private var theme
    @State private var choosing = false
    var target: MeetingTarget?
    var face = Face.square(28)

    var body: some View {
        let listener = deps.listener
        let recording = listener.busy && listener.target == target
        let identifier = target.map { "\(AccessibilityIdentifier.stageSession($0.sessionId)).meeting" } ?? "dosi.listen"
        let title: LocalizedStringKey = recording ? "Stop listening" : "Record meeting"
        let press = {
            if recording {
                listener.stop()
            } else {
                choosing = true
            }
        }
        Group {
            switch face {
            case let .square(size):
                IconButton(title: title, symbol: recording ? .stop : .listen, identifier: identifier, size: size, active: recording,
                           open: choosing, action: press)
            case let .bar(named):
                // Without its name the key keeps the waveform while it records: a bare stop would read as the chat's own.
                Button(action: press) {
                    let words = HStack(spacing: 6) {
                        Image(icon: recording && named ? .stop.fill : .listen).font(scaled: 12, weight: .semibold)
                        if named {
                            Text(title)
                        }
                    }
                    .appTextStyle(.footnote).fontWeight(.medium)
                    if recording {
                        words.foregroundStyle(theme.colors.accentStrong)
                    } else {
                        words
                    }
                }
                .buttonStyle(.factKey(open: choosing || recording))
                .help(title)
                .accessibilityLabel(Text(title))
                .accessibilityIdentifier(identifier)
            }
        }
        .disabled(listener.phase == .stopping || (!recording && (listener.busy || listener.recordingOnHost)))
        .kodosiPopover(isPresented: $choosing, arrowEdge: .top, alignment: face.side) {
            MeetingStart(target: target, identifier: identifier) { choosing = false }
        }
        .onChange(of: target) { choosing = false }
    }
}
