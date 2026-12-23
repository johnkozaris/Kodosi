import KodosiBridge
import KodosiDesign
import SwiftUI

struct DosiComposer: View {
    @Environment(AppDependencies.self) private var deps
    @Environment(\.theme) private var theme
    let focus: MessageFocus

    private var draft: Binding<String> {
        Binding {
            let talk = deps.dosiDictation
            return talk.phase == .off ? deps.dosi.draft : TalkWords.joined(deps.dosi.draft, talk.words)
        } set: { edited in
            deps.dosiDictation.end(keepingWords: false)
            deps.dosi.draft = edited
        }
    }

    private var typed: Bool {
        deps.dosi.typed || (deps.dosiDictation.phase != .off && deps.dosiDictation.words.contains { !$0.isWhitespace })
    }

    private var canSend: Bool {
        deps.dosi.complete && deps.dosi.status.takesMessages
    }

    private var stops: Bool {
        deps.dosi.status.busy && deps.dosiDictation.phase == .off && !typed
    }

    var body: some View {
        let dosi = deps.dosi
        let talk = deps.dosiDictation
        let focused = focus.isFocused
        let shape = RoundedRectangle(cornerRadius: 20, style: .continuous)
        VStack(alignment: .leading, spacing: 6) {
            DosiQueue(dosi)
            if let session = deps.dosiCanvas, session.hasDesktopRun {
                DesktopStrip(DesktopTools(session, store: deps.canvas))
                    .onChange(of: deps.canvas.watchingWindow(session)) { _, watching in
                        if watching { deps.workbench.showDosiCanvas(on: session.hostDeviceId) }
                    }
            }
            DosiConnectionNote(dosi, account: deps.account)
            DraftAttachmentError(dosi.attachments)
            if !dosi.attachments.isEmpty {
                ChatDraftFiles(dosi.attachments, identifier: "dosi").disabled(dosi.sending)
            }
            if let trouble = talk.trouble {
                TalkTroubleNote(trouble: trouble, identifier: "dosi.dictate") { talk.trouble = nil }
            }
            if talk.phase != .off {
                HStack(spacing: 6) {
                    TalkLevel(level: talk.level, live: talk.phase == .listening)
                    Text(talk.phase == .listening ? DosiFace.Mood.listening.label : String(localized: "Starting"))
                        .appTextStyle(.footnote).foregroundStyle(theme.colors.inkMuted)
                    if talk.usingSoniox {
                        Text(verbatim: "Soniox").appTextStyle(.footnote).foregroundStyle(theme.colors.inkMuted)
                    }
                    Spacer()
                    Button("Cancel") {
                        talk.end(keepingWords: false)
                        focus.take()
                    }
                    .buttonStyle(.kodosi(.secondary, size: .small))
                    .keyboardShortcut(.cancelAction)
                    .accessibilityIdentifier("dosi.dictate.cancel")
                }
                .padding(.horizontal, 5)
            }
            HStack(alignment: .bottom, spacing: 4) {
                LookingDosiFace(mood: dosi.mood(listening: focused), follows: !dosi.status.busy && !focused)
                    .fold(FoldPart.face)
                    .frame(width: 30, height: 30)
                DosiInput(String(localized: "Ask Dosi"), text: draft, focus: focus, enabled: deps.dosi.status.takesMessages, submit: send) {
                    if talk.phase == .off {
                        deps.workbench.sidebar.dosiOpen = false
                    } else {
                        talk.end(keepingWords: false)
                    }
                    return true
                }
                .arrive(delay: talk.phase == .off ? 0.12 : 0, rise: 0)
                ChatAttachKey(dosi.attachments, enabled: deps.dosi.status.takesMessages && !dosi.sending, identifier: "dosi.attach")
                    .id(ObjectIdentifier(dosi.attachments))
                if deps.dosi.status.takesMessages || deps.callForDosi {
                    MeetingKey(face: .square(30))
                }
                if let session = deps.dosiCanvas, session.kind == .local, session.hasPrivateDesktop, !deps.canvas.watchingWindow(session) {
                    TakeoverKey(DesktopTools(session, store: deps.canvas))
                }
                action
            }
            .takesFiles(dosi.attachments, enabled: deps.dosi.status.takesMessages && !dosi.sending)
            .padding(5)
            .background {
                RaisedBackground(shape: shape, fill: theme.colors.lifted, elevation: focused ? .lifted : .resting)
                    .fold(FoldPart.box)
            }
            .overlay {
                shape.strokeBorder(theme.colors.accent.mix(with: theme.colors.lifted, by: 0.5), lineWidth: 1.5)
                    .opacity(focused ? 1 : 0)
            }
            .contentShape(shape)
            .onTapGesture(perform: focus.take)
        }
        .padding(.horizontal, 10).padding(.bottom, 10).padding(.top, 6)
        .task { await talk.findAvailable() }
        .animation(theme.motion.snappy, value: typed)
        .animation(theme.motion.snappy, value: stops)
        .animation(theme.motion.spring, value: dosi.queued.map(\.id))
        .animation(theme.motion.hover, value: focused)
    }

    private func send() {
        if deps.dosiDictation.phase != .off {
            finishDictation()
            return
        }
        guard canSend else { return }
        deps.sendToDosi()
    }

    private func finishDictation() {
        Task {
            await deps.dosiDictation.finish()
            focus.take()
        }
    }

    private var action: some View {
        HStack(spacing: 4) {
            DictationKey(finished: focus.take)
            if deps.dosiDictation.phase != .off {
                EmptyView()
            } else if stops {
                StopKey { deps.dosi.stop() }
                    .tip(deps.settings.shortcuts.keys(for: .stopDosi).first.map { Text("Stop (\($0.label))") } ?? Text("Stop"))
                    .accessibilityIdentifier("dosi.stop")
                    .transition(AnyTransition.pop)
            } else if typed || !deps.dosiDictation.available || !deps.dosi.status.takesMessages {
                SendKey(enabled: canSend, working: deps.dosi.sending, action: send)
                    .tip("Send").accessibilityLabel(Text("Send")).accessibilityIdentifier("dosi.send")
                    .transition(AnyTransition.pop)
            }
        }
    }
}

/// Starts to dictate to Dosi, and stops it.
private struct DictationKey: View {
    @Environment(AppDependencies.self) private var deps
    @Environment(\.theme) private var theme
    let finished: () -> Void

    var body: some View {
        let talk = deps.dosiDictation
        if talk.phase != .off {
            StopKey(tint: theme.colors.accent, label: Text("Stop dictation")) {
                Task {
                    await talk.finish()
                    finished()
                }
            }
            .tip("Stop dictation")
            .accessibilityIdentifier("dosi.dictate.stop")
            .transition(AnyTransition.pop)
        } else if talk.available, deps.dosi.status.takesMessages, !deps.talkingToWindow {
            IconButton(title: "Dictate message", symbol: .mic, identifier: "dosi.dictate", size: 30, action: deps.dictateToDosi)
                .accessibilityAddTraits(.startsMediaSession)
                .disabled(deps.listener.busy)
                .transition(AnyTransition.pop)
        }
    }
}

struct DosiVoiceKeys: View {
    @Environment(AppDependencies.self) private var deps

    var body: some View {
        if deps.dosi.status.takesMessages || deps.callForDosi {
            HStack(spacing: 2) {
                MeetingKey()
                DictationKey { deps.workbench.askDosi() }
            }
            .task { await deps.dosiDictation.findAvailable() }
        }
    }
}
