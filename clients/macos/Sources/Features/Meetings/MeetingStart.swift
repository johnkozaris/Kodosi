import AppKit
import KodosiBridge
import KodosiDesign
import KodosiListen
import SwiftUI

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

    private var selected: ListenSource? {
        let choice = chosen ?? sources.first(where: \.playing)?.kind
        return (sources + [.everything, .room]).first { $0.kind == choice }
    }

    /// The state of the speech account that writes the words. Without one the Mac does it.
    private var speech: UInt64? {
        local ? nil : SpeechAccount.shared.active
    }

    var body: some View {
        VStack(alignment: .leading, spacing: 10) {
            Text("Record meeting").appTextStyle(.headline).foregroundStyle(theme.colors.ink)
            whatToHear
            options
            agreement
            if speech == nil { speechModels }
            HStack {
                Spacer()
                startKey
            }
        }
        .padding(14).frame(width: 300)
        .onAppear { epoch = deps.accountEpoch }
        .onChange(of: deps.accountEpoch) { done() }
        .onChange(of: deps.listener.busy) { done() }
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

    private var models: SpeechModels {
        deps.listener.models
    }

    private var whatToHear: some View {
        VStack(alignment: .leading, spacing: 1) {
            let apps = VStack(alignment: .leading, spacing: 1) {
                ForEach(sources) { row($0) }
            }
            if sources.count > 4 {
                ScrollView { apps }.frame(height: 131)
            } else {
                apps
            }
            row(.everything)
            row(.room)
        }
    }

    @ContentBuilder private var options: some View {
        @Bindable var listener = deps.listener
        @Bindable var models = models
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
    }

    /// Everyone who speaks knows. It counts for the one source it was given for.
    private var agreement: some View {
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
    }

    /// The models that write the words on this Mac, as long as they are not there.
    @ContentBuilder private var speechModels: some View {
        if let share = models.downloading {
            ModelDownloadProgress(share: share, label: Text("Downloading the speech models (\(models.size))"))
                .accessibilityIdentifier("\(identifier).downloading")
        } else if let error = models.failure {
            HStack {
                Text(verbatim: error.message).appTextStyle(.footnote).foregroundStyle(theme.colors.caution)
                if error.retryable {
                    Button("Try again") { Task { await models.prepare(retry: true) } }
                        .buttonStyle(.kodosi(.secondary, size: .small))
                }
            }
        } else if models.ready == false {
            Text("The first start downloads the speech models (\(models.size)).")
                .appTextStyle(.footnote).foregroundStyle(theme.colors.inkMuted).fixedSize(horizontal: false, vertical: true)
        }
    }

    private var startKey: some View {
        Button("Start") {
            if let selected, acknowledged == selected.kind {
                done()
                if deps.accountEpoch == epoch {
                    deps.startMeeting(selected, target: target, notes: deps.listener.notes, speech: speech)
                }
            }
        }
        .buttonStyle(.kodosi(.primary, size: .small))
        .keyboardShortcut(.defaultAction)
        .disabled(selected == nil || acknowledged != selected?.kind || (speech == nil && models.failure?.retryable == false))
        .accessibilityIdentifier("\(identifier).start")
    }

    private func row(_ source: ListenSource) -> some View {
        let selected = source.kind == selected?.kind
        return Button { chosen = source.kind } label: {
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
