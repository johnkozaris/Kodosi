import AppKit
import KodosiBridge
import KodosiDesign
import KodosiListen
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

/// The picker of a meeting: what to listen to, and that everyone knows. It starts the recording itself.
struct MeetingStart: View {
    @Environment(AppDependencies.self) private var deps
    @Environment(\.theme) private var theme
    let target: MeetingTarget?
    let identifier: String
    /// The picker is over: a recording started, or the account or the listener changed under it.
    let done: () -> Void
    @State private var epoch: UInt64?
    @State private var sources: [ListenSource] = []
    @State private var chosen: ListenSource.Kind?
    @State private var acknowledged: ListenSource.Kind?
    @State private var local = false

    var body: some View {
        @Bindable var listener = deps.listener
        @Bindable var models = listener.models
        let offered = sources + [.everything, .room]
        let choice = chosen ?? sources.first(where: \.playing)?.kind
        let selected = offered.first { $0.kind == choice }
        let speech = local ? nil : SpeechAccount.shared.active
        VStack(alignment: .leading, spacing: 10) {
            Text("Record meeting").appTextStyle(.headline).foregroundStyle(theme.colors.ink)
            VStack(alignment: .leading, spacing: 1) {
                let apps = VStack(alignment: .leading, spacing: 1) {
                    ForEach(sources) { source in
                        row(source, selected: choice == source.kind)
                    }
                }
                if sources.count > 4 {
                    ScrollView { apps }.frame(height: 131)
                } else {
                    apps
                }
                row(.everything, selected: choice == .everything)
                row(.room, selected: choice == .room)
            }
            if SpeechAccount.shared.state.enabled {
                Toggle("Use on-device speech for this meeting", isOn: $local)
                    .toggleStyle(TickStyle())
            }
            if speech == nil, SpeechModels.languages.count > 1 {
                Picker("Language", selection: $models.language) {
                    ForEach(SpeechModels.languages, id: \.self) { code in
                        Text(verbatim: Locale.current.localizedString(forIdentifier: code)?.localizedCapitalized ?? code).tag(code)
                    }
                }
                .pickerStyle(.menu).fixedSize()
                .accessibilityIdentifier("\(identifier).language")
            }
            Toggle(isOn: $listener.notes) { Text("Write notes at the end") }
                .toggleStyle(TickStyle())
                .accessibilityIdentifier("\(identifier).notes")
            Toggle(isOn: Binding(get: { selected != nil && acknowledged == selected?.kind }, set: { knows in
                acknowledged = knows ? selected?.kind : nil
                if knows {
                    chosen = selected?.kind
                }
            })) {
                if speech != nil {
                    Text("Everyone agrees to send the meeting audio to Soniox for transcription.")
                        .fixedSize(horizontal: false, vertical: true)
                } else {
                    Text("Everyone knows about the transcript")
                }
            }
            .toggleStyle(TickStyle())
            .disabled(selected == nil)
            .accessibilityIdentifier("\(identifier).known")
            if speech == nil, let share = models.downloading {
                ModelDownloadProgress(share: share, label: Text("Downloading the speech models (\(models.size))"))
                    .accessibilityIdentifier("\(identifier).downloading")
            } else if speech == nil, let error = models.failure {
                HStack {
                    Text(verbatim: error.message).appTextStyle(.footnote).foregroundStyle(theme.colors.caution)
                    if error.retryable {
                        Button("Try again") { Task { await models.prepare(retry: true) } }
                            .buttonStyle(.kodosi(.secondary, size: .small))
                    }
                }
            } else if speech == nil, models.ready == false {
                Text("The first start downloads the speech models (\(models.size)).")
                    .appTextStyle(.footnote).foregroundStyle(theme.colors.inkMuted).fixedSize(horizontal: false, vertical: true)
            }
            HStack {
                Spacer()
                Button("Start") {
                    if let selected, acknowledged == selected.kind {
                        done()
                        if deps.accountEpoch == epoch {
                            deps.startMeeting(selected, target: target, notes: listener.notes, speech: speech)
                        }
                    }
                }
                .buttonStyle(.kodosi(.primary, size: .small))
                .keyboardShortcut(.defaultAction)
                .disabled(selected == nil || acknowledged != selected?.kind || (speech == nil && models.failure?.retryable == false))
                .accessibilityIdentifier("\(identifier).start")
            }
        }
        .padding(14).frame(width: 300)
        .onAppear { epoch = deps.accountEpoch }
        .onChange(of: deps.accountEpoch) { done() }
        .onChange(of: listener.busy) { done() }
        .onChange(of: selected?.kind) { acknowledged = nil }
        .onChange(of: speech) { acknowledged = nil }
        .task {
            while !Task.isCancelled {
                sources = ListenSource.apps()
                try? await Task.sleep(for: .seconds(2))
            }
        }
        .task(id: speech == nil ? models.language : nil) {
            if speech == nil { await models.prepare() }
        }
    }

    private func row(_ source: ListenSource, selected: Bool) -> some View {
        Button { chosen = source.kind } label: {
            HStack(spacing: 9) {
                Group {
                    if let bundle = source.bundle {
                        Image(nsImage: NSWorkspace.shared.icon(forFile: bundle.path)).resizable()
                    } else {
                        Image(icon: source.kind == .room ? .mic : .speaker).font(scaled: 12, weight: .semibold)
                            .foregroundStyle(theme.colors.inkMuted)
                    }
                }
                .frame(width: 18, height: 18)
                Text(Self.name(of: source)).appTextStyle(.body).foregroundStyle(theme.colors.ink).lineLimit(1)
                if source.playing {
                    Image(icon: .listen).font(scaled: 10, weight: .semibold).foregroundStyle(theme.colors.accentStrong)
                        .accessibilityLabel(Text("Plays sound"))
                }
                Spacer(minLength: 8)
                if selected {
                    Image(icon: .check).font(scaled: 11, weight: .bold).foregroundStyle(theme.colors.accentStrong)
                }
            }
            .padding(.horizontal, 10).frame(minHeight: 32)
            .contentShape(Rectangle())
            .background {
                RoundedRectangle(cornerRadius: Radius.sm, style: .continuous)
                    .fill(selected ? theme.colors.accent.opacity(0.12) : .clear)
            }
        }
        .buttonStyle(.plain)
        .help(Self.name(of: source))
        .accessibilityAddTraits(selected ? .isSelected : [])
        .accessibilityIdentifier("\(identifier).source.\(Self.token(of: source))")
    }

    private static func name(of source: ListenSource) -> String {
        switch source.kind {
        case .everything: String(localized: "All sound of this Mac")
        case .room: String(localized: "People in this room")
        case .app: source.name
        }
    }

    private static func token(of source: ListenSource) -> String {
        switch source.kind {
        case .everything: "everything"
        case .room: "room"
        case .app: AccessibilityIdentifier.token(source.name)
        }
    }
}

private struct ModelDownloadProgress: View {
    @Environment(\.theme) private var theme
    let share: Double
    let label: Text

    var body: some View {
        HStack(spacing: 7) {
            if share > 0 {
                ProgressRing(value: share, size: 14, lineWidth: 2)
            } else {
                Spinner(size: 14)
            }
            label.fixedSize(horizontal: false, vertical: true)
            Text(share, format: .percent.precision(.fractionLength(0))).monospacedDigit().fixedSize()
        }
        .appTextStyle(.footnote).foregroundStyle(theme.colors.inkMuted)
        .accessibilityElement(children: .combine)
    }
}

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
