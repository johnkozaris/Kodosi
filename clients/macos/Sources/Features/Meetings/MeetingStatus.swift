import KodosiBridge
import KodosiDesign
import KodosiListen
import SwiftUI

extension CallListener.AudioIssue {
    var message: String {
        switch self {
        case .microphone: String(localized: "Kodosi may not use the microphone.")
        case .systemAudio: String(localized: "Allow System Audio Recording Only.")
        case .noCallAudio, .quiet: String(localized: "No call audio. Check System Audio Recording Only.")
        }
    }
}

struct MeetingStatus: View {
    @Environment(AppDependencies.self) private var deps

    var body: some View {
        let listener = deps.listener
        let id = listener.target == nil ? "dosi.listen" : "meeting"
        VStack(spacing: 6) {
            if listener.busy {
                MeetingBar(identifier: id)
            }
            if let issue = listener.audioIssue {
                let key = issue == .microphone ? "\(id).microphone" : "\(id).audio"
                CautionNote(message: issue.message, lines: 3, identifier: key, dismiss: { listener.audioIssue = nil }) {
                    IconButton(title: "Open System Settings", symbol: .settings, identifier: "\(key).settings", size: 24) {
                        Privacy.open(issue == .microphone ? .microphone : .screenRecording)
                        listener.audioIssue = nil
                    }
                }
                .padding(.horizontal, 10)
            }
        }
    }
}

private struct MeetingBar: View {
    @Environment(AppDependencies.self) private var deps
    @Environment(\.theme) private var theme
    let identifier: String

    var body: some View {
        let listener = deps.listener
        HStack(spacing: 8) {
            switch listener.phase {
            case .preparing:
                sessionKey(compact: true)
                if let share = listener.models.downloading, !listener.usingSoniox {
                    ModelDownloadProgress(share: share, label: Text("Downloading the speech models"))
                } else {
                    Spinner(size: 14)
                    Text("Starting").appTextStyle(.footnote).foregroundStyle(theme.colors.inkMuted)
                }
            case .listening, .stopping:
                if listener.usingSoniox { Text(verbatim: "Soniox").appTextStyle(.footnote) }
                ViewThatFits(in: .horizontal) {
                    recording(compact: false, meters: true)
                    recording(compact: true, meters: true)
                    recording(compact: true, meters: false)
                }
            case let .stopFailed(message):
                Text(message).appTextStyle(.footnote).foregroundStyle(theme.colors.caution).lineLimit(2).help(message)
            case .off:
                EmptyView()
            }
            Button(stopTitle) { listener.stop() }
                .buttonStyle(.kodosi(.secondary, size: .small))
                .fixedSize()
                .disabled(listener.phase == .stopping)
                .accessibilityIdentifier("\(identifier).stop")
        }
        .padding(.horizontal, 12).padding(.vertical, 8)
        .background { BezelBackground(shape: RoundedRectangle(cornerRadius: 14, style: .continuous), fill: theme.colors.raised, bezel: .quiet) }
        .padding(.horizontal, 10)
        .accessibilityElement(children: .contain)
        .accessibilityIdentifier(listener.target == nil ? "dosi.listening" : "meeting.recording")
    }

    private var stopTitle: LocalizedStringKey {
        switch deps.listener.phase {
        case .stopping: "Stopping"
        case .stopFailed: "Try again"
        default: "Stop"
        }
    }

    @ContentBuilder
    private func sessionKey(compact: Bool) -> some View {
        if let target = deps.listener.target, let session = deps.session(target.sessionId) {
            Button {
                if deps.opener.open(session.id) {
                    deps.stage.openCanvas(session.id, at: .files)
                }
            } label: {
                HStack(spacing: 6) {
                    AgentMark(session: session, size: 18)
                    if !compact {
                        Text(session.name).appTextStyle(.subhead).lineLimit(1)
                    }
                }
            }
            .buttonStyle(.plain)
            .help(session.name)
            .accessibilityLabel(Text(session.name))
            .accessibilityIdentifier("meeting.session")
        }
    }

    private func recording(compact: Bool, meters: Bool) -> some View {
        let listener = deps.listener
        return HStack(spacing: 8) {
            sessionKey(compact: compact)
            if listener.phase == .listening {
                BreathingDot(color: theme.colors.danger, size: 7)
            } else {
                Circle().fill(theme.colors.danger).frame(width: 7, height: 7)
            }
            if let source = listener.source {
                let label = Self.listening(to: source)
                Text(compact && !source.name.isEmpty ? source.name : label)
                    .appTextStyle(.footnote).fontWeight(.medium).foregroundStyle(theme.colors.ink).lineLimit(1)
                    .help(label).accessibilityLabel(Text(label))
            }
            if let since = listener.since, listener.phase == .listening {
                Text(since, style: .timer).appTextStyle(.footnote).monospacedDigit().foregroundStyle(theme.colors.inkMuted)
                    .fixedSize()
            }
            Spacer(minLength: 4)
            if meters {
                if listener.source?.kind == .room {
                    LevelBar(level: listener.levels[.others] ?? 0).tip("The room").accessibilityLabel(Text("The room"))
                } else {
                    LevelBar(level: listener.levels[.you] ?? 0).tip("You").accessibilityLabel(Text("You"))
                    LevelBar(level: listener.levels[.others] ?? 0).tip("The call").accessibilityLabel(Text("The call"))
                }
            }
        }
    }

    private static func listening(to source: ListenSource) -> String {
        switch source.kind {
        case .everything: String(localized: "Listening to this Mac")
        case .room: String(localized: "Listening to this room")
        case .app: String(localized: "Listening to \(source.name)")
        }
    }
}

private struct LevelBar: View {
    @Environment(\.theme) private var theme
    let level: Double

    var body: some View {
        let clamped = min(max(level, 0), 1)
        Capsule().fill(theme.colors.ink.opacity(0.12))
            .frame(width: 26, height: 4)
            .overlay(alignment: .leading) {
                Capsule().fill(theme.colors.ready)
                    .frame(width: 26, height: 4)
                    .scaleEffect(x: clamped, y: 1, anchor: .leading)
            }
            .clipShape(Capsule())
            .animation(theme.motion.reduced ? nil : .linear(duration: 0.1), value: clamped)
    }
}
