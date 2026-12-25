import KodosiBridge
import SwiftUI

public extension EnvironmentValues {
    @Entry var meetingUsesMicrophone = false
}

struct ChatDock<ModelKey: View, BarKey: View>: View {
    @Environment(\.theme) private var theme
    @Environment(\.takesKeys) private var takesKeys
    @Environment(\.meetingUsesMicrophone) private var meetingUsesMicrophone
    @Environment(\.horizontalSizeClass) private var width
    @Environment(\.verticalSizeClass) private var height
    @Bindable var chat: SessionChat
    let agent: AgentKind
    let names: [String]
    let canChangeModel: Bool
    let focus: MessageFocus
    #if os(macOS)
        let selectChat: (() -> Void)?
        private static var activityMinimum: CGFloat { 48 }
        private static var questionMinimum: CGFloat { 112 }
    #else
        @State private var editingReply: ChatTarget?
        private static var activityMinimum: CGFloat { 0 }
        private static var questionMinimum: CGFloat { 0 }
    #endif
    let modelKey: (_ facts: ChatFacts, _ open: Binding<Bool>) -> ModelKey
    let barKey: (_ named: Bool) -> BarKey
    let goOn: (() -> Void)?
    let showTerminal: () -> Void
    #if os(iOS)
        let find: () -> Void
    #endif
    let sent: () -> Void
    @State private var sends = 0
    @State private var picked: String?
    /// The person closed the list of commands, until the next letter.
    @State private var closed = false
    @State private var modelOpen = false
    @State private var usageOpen = false
    @State private var settingsOpen = false
    @State private var talk = ChatTalk()
    @State private var mentions = MentionSearch()
    @FocusState private var filling: Bool

    /// The person began a message that is not in the box yet.
    private var writes: Bool {
        chat.answering == nil && (talk.phase != .off || focus.isRaised)
    }

    private var stops: Bool {
        chat.working && (!chat.unsent || chat.answering?.body == .terminal)
    }

    private var offered: [ChatCommand] {
        guard !closed, chat.answering == nil, chat.quote == nil, !chat.literalDraft else { return [] }
        return ChatCommandMatch.commands(chat.commands, for: chat.draft)
    }

    private var peers: [MentionTarget] {
        chat.peers.map(MentionTarget.init(peer:))
    }

    private var inline: Bool {
        height == .compact && focus.isRaised
    }

    private var questionLimit: CGFloat {
        #if os(iOS)
            if height == .compact { return 176 }
        #endif
        return AskRoom.card(theme)
    }

    private var placeholder: String {
        guard let ask = chat.answering else { return String(localized: "Message \(agent.label)", bundle: .module) }
        return ask.body == .terminal ? "" : String(localized: "Or say what to do instead", bundle: .module)
    }

    var body: some View {
        let ask = chat.question
        let tasks = chat.tasks.contains { $0.state != .done } ? chat.tasks : []
        let helpers = chat.workingHelpers
        let waiting = chat.queued.filter { !$0.starting }
        // What comes above the box brings its own animation, and the box stays where it is. On the Mac the dock is a page of its
        // own that grows at its top, so a layout that moves would lift the box first and let it slide down again.
        VStack(alignment: .leading, spacing: 8) {
            if !tasks.isEmpty || !helpers.isEmpty || !waiting.isEmpty {
                HeightLimit(ask == nil ? 220 : 88, minimum: Self.activityMinimum) {
                    ChatDockActivity(chat: chat, agent: agent, tasks: tasks, helpers: helpers, waiting: waiting, showTerminal: showTerminal)
                        .id(ObjectIdentifier(chat))
                }
                .transition(rise)
            }
            question(ask)
            problems
            // A phone on its side has no room for both, the form that a person fills in and the message box.
            if height != .compact || !filling { writing }
        }
        .padding(.horizontal, 10).padding(.top, 4).padding(.bottom, 8)
        .chatColumn()
        .onChange(of: chat.draft) {
            picked = nil
            closed = false
        }
        .task(id: writes ? ObjectIdentifier(chat) : nil) {
            guard writes else { return }
            chat.writing = true
            await untilCancelled()
            chat.writing = false
        }
        .onChange(of: chat.drafted) {
            continueDraft()
            takeKeys()
        }
        #if !os(macOS)
        .onChange(of: takesKeys) { _, allowed in
            if !allowed { focus.leave() }
        }
        .onChange(of: chat.draftsRestored) {
            if chat.answering == nil { continueDraft() }
        }
        #endif
        .talking(talk, in: chat)
        .task { await talk.findAvailable() }
        #if os(iOS)
            .sensoryFeedback(.impact(weight: .light), trigger: sends + chat.pendingAnswers) { before, after in after > before }
            .onChange(of: chat.answering?.id) { mentions.selection = nil }
            .onChange(of: ask?.id) {
                // A phone on its side has room for the question once the keyboard is gone. Nobody loses words by that.
                if ask != nil, inline, !chat.unsent { focus.leave() }
            }
        #endif
    }

    private var rise: AnyTransition { AnyTransition.rise.animation(theme.motion.spring) }
    private var fade: AnyTransition { .opacity.animation(theme.motion.fade) }

    /// What the agent asks, or what comes next when it asks nothing.
    @ContentBuilder
    private func question(_ ask: ChatAsk?) -> some View {
        if let ask {
            if !inline {
                HeightLimit(questionLimit, minimum: Self.questionMinimum) {
                    ChatAskCard(chat: chat, ask: ask, agent: agent, filling: $filling, showTerminal: showTerminal)
                        .disabled(!chat.canWrite)
                }
                .id(ask.id).transition(rise)
            }
        } else if chat.pendingAnswers > 0 {
            ProgressCaption(text: String(localized: "Waiting for \(agent.label)", bundle: .module)).transition(fade)
        } else if let goOn, !chat.working {
            Button(action: goOn) { Text("Continue", bundle: .module) }
                .buttonStyle(.kodosi(.secondary, size: .small))
                .accessibilityIdentifier("chat.continue")
                .transition(rise)
        }
    }

    @ContentBuilder
    private var problems: some View {
        if let failure = chat.failure {
            HStack {
                ChatDockFailure(text: Text(failure))
                if chat.canReopen {
                    Button { chat.reopenIfNeeded() } label: { Text("Try again", bundle: .module) }
                        .buttonStyle(.kodosi(.secondary, size: .small))
                }
            }
            .transition(fade)
        } else if chat.unconfirmedAnswer != nil {
            ChatDockFailure(text: chat.linked
                ? Text("Your answer was not confirmed. Check before sending again.", bundle: .module)
                : Text("Reconnecting", bundle: .module))
        }
        if chat.answering == nil {
            DraftAttachmentError(chat.attachments).accessibilityIdentifier("chat.refusal")
        }
    }

    @ContentBuilder
    private var writing: some View {
        if chat.loaded, chat.state == .away {
            Text("No agent runs in this session", bundle: .module)
                .appTextStyle(.footnote).foregroundStyle(theme.colors.inkFaint)
                .frame(maxWidth: .infinity).padding(.vertical, 10)
                .accessibilityIdentifier("chat.away")
                .transition(fade)
        } else {
            let commands = offered
            let found = commands.isEmpty ? mentions.found(in: chat.draft, focused: focus.isFocused, targets: peers) : []
            ComposerStack {
                if !commands.isEmpty {
                    ChatCommandList(commands: commands, selected: selectedCommand(in: commands)?.id, picked: $picked, choose: choose)
                        .transition(AnyTransition.rise.animation(theme.motion.snappy))
                } else if !found.isEmpty {
                    MentionSuggestions(
                        suggestions: found, highlighted: mentions.current(in: found), identifier: "chat.mention",
                        pick: mention, handOff: handOff,
                    )
                    .transition(AnyTransition.rise.animation(theme.motion.snappy))
                }
                ChatTalkArea(talk: talk, chat: chat, stop: stopTalking, edit: edit) { composer.geometryGroup() }
                    .layoutPriority(1)
            }
            .layoutPriority(1)
            .transition(fade)
        }
    }

    private var composer: some View {
        VStack(alignment: .leading, spacing: 0) {
            if chat.answering == nil, let quote = chat.quote {
                HStack(alignment: .top, spacing: 8) {
                    Image(icon: .quote).font(mac: 10, ios: .caption).foregroundStyle(theme.colors.accent)
                        .padding(.top, 2).accessibilityHidden(true)
                    Text(verbatim: quote).appTextStyle(.footnote).foregroundStyle(theme.colors.inkMuted).lineLimit(2)
                    Spacer(minLength: 4)
                    IconButton(title: "Remove", bundle: .module, symbol: .close, identifier: "chat.quote.remove", size: 22) {
                        chat.quote = nil
                    }
                }
                .padding(.horizontal, 9).padding(.vertical, 6)
                .well(Radius.sm)
                .overlay(alignment: .leading) {
                    RoundedRectangle(cornerRadius: 1).fill(theme.colors.accent).frame(width: 2)
                        .padding(.vertical, 4)
                }
                .padding(.horizontal, 8).padding(.top, 7)
            }
            if chat.answering == nil, !chat.attachments.isEmpty {
                ChatDraftFiles(chat.attachments, identifier: "chat").transition(rise)
            }
            #if os(iOS)
                let layout = inline ? AnyLayout(HStackLayout(alignment: .bottom, spacing: 4)) : AnyLayout(VStackLayout(spacing: 0))
                layout {
                    field
                    keys
                }
            #else
                field
                keys
            #endif
        }
        .composerField(focused: focus.isFocused)
        .animation(theme.motion.hover, value: focus.isFocused)
        #if os(macOS)
            // The field with the keyboard takes words itself. A selection that a person moves in it must not be added again.
            .takesFiles(chat.attachments, words: focus.isFocused ? nil : chat.messageDraft, enabled: chat.canWriteMessage)
        #endif
    }

    private var field: some View {
        #if os(iOS)
            // The system's field can write what it held once more after the box turned. So its words stay tied to what they were for.
            let ask = chat.answering
            let words = Binding { chat[wordsFor: ask] } set: { chat[wordsFor: ask] = $0 }
        #else
            let words = $chat.draft
        #endif
        return MessageField(
            placeholder, text: words, mentions: $mentions, targets: { peers }, focus: focus, lines: 8,
            enabled: chat.canCompose, identifier: "chat.input", submit: send,
        )
        .offering(.init(take: takeCommand, move: moveCommand, dismiss: dismissCommands), covered: modelOpen || usageOpen || settingsOpen)
        #if os(iOS)
            .task(id: editingReply) {
                guard let reply = editingReply else { return }
                editingReply = nil
                if reply == chat.replyTarget { focus.take() }
            }
        #endif
            .padding(.horizontal, 10).padding(.top, 7).padding(.bottom, 4)
    }

    private var keys: some View {
        HStack(spacing: 4) {
            if chat.canTurnToQuestion || (inline && chat.question != nil) {
                IconButton(title: "Answer", bundle: .module, symbol: .ask, identifier: "chat.ask.show", size: 30, active: true, action: turnToQuestion)
            }
            ChatAttachKey(chat.attachments, enabled: chat.canWriteMessage, identifier: "chat.attach")
                .id(ObjectIdentifier(chat.attachments))
            ChatFactKeys(facts: chat.facts, modelKey: modelKey, barKey: barKey, modelOpen: $modelOpen, usageOpen: $usageOpen,
                         settings: chat.commands.contains { $0.opens == .settings } ? chat : nil,
                         settingsOpen: $settingsOpen)
                .frame(maxWidth: inline ? nil : .infinity, alignment: .leading)
            if talk.available {
                TalkKey(enabled: chat.canCompose && !chat.sending && !meetingUsesMicrophone,
                        title: Text("Dictate message", bundle: .module), action: startTalking)
                    .transition(AnyTransition.pop)
            }
            if stops {
                StopKey { chat.stop() }
                    .disabled(!chat.canWrite)
                    .tip(Text("Stop", bundle: .module))
                    .accessibilityIdentifier("chat.stop")
                    .transition(AnyTransition.pop)
            } else if chat.unsent || !talk.available {
                SendKey(enabled: chat.sendable, working: chat.sending, action: send)
                    .tip(Text("Send", bundle: .module))
                    .accessibilityLabel(Text("Send", bundle: .module))
                    .accessibilityIdentifier("chat.send")
                    .transition(AnyTransition.pop)
            }
        }
        .animation(theme.motion.snappy, value: stops)
        .animation(theme.motion.snappy, value: chat.unsent)
        #if os(iOS)
            // On the Mac, Find in chat is a command of the app with a key the person can change.
            .background {
                if !chat.isEmpty, takesKeys {
                    Button(action: find) { EmptyView() }
                        .keyboardShortcut("f", modifiers: .command)
                        .hidden()
                }
            }
        #endif
    }

    /// A phone on its side has no room for the question while the keyboard is there.
    private func turnToQuestion() {
        chat.turnToQuestion()
        #if os(macOS)
            takeKeys()
        #else
            if inline { focus.leave() } else { focus.take() }
        #endif
    }

    private func startTalking() {
        guard !meetingUsesMicrophone else { return }
        #if os(macOS)
            selectChat?()
        #endif
        focus.leave()
        talk.begin(in: chat, names: [agent.label] + names)
    }

    private func stopTalking() {
        Task {
            await talk.finish()
            #if os(macOS)
                takeKeys()
            #endif
        }
    }

    private func takeKeys() {
        if takesKeys { focus.take() }
    }

    private func continueDraft() {
        mentions.moveCaret(to: chat.draft.endIndex, in: chat.draft)
    }

    private func edit() {
        talk.end()
        #if os(macOS)
            takeKeys()
        #else
            editingReply = chat.replyTarget
        #endif
    }

    private var send: () -> Void {
        let target = chat.replyTarget
        return {
            guard talk.phase == .off, let target, target == chat.replyTarget, chat.sendable else { return }
            submit()
        }
    }

    private func submit() {
        mentions.reset()
        if let control = chat.control(of: chat.draft), open(control) {
            chat.draft = ""
        } else if chat.submit() {
            didSend()
        }
    }

    private func didSend() {
        mentions.reset()
        sends += 1
        sent()
        if width == .compact { focus.lower() }
    }

    private func mention(_ target: MentionTarget) {
        mentions.pick(target, in: &chat.draft)
        takeKeys()
    }

    private func handOff(_ target: MentionTarget) {
        guard let peer = chat.peers.first(where: { $0.terminal == target.id }), chat.handOff(peer) else { return }
        mentions.remove(from: &chat.draft)
        didSend()
    }

    private func open(_ control: ChatControl) -> Bool {
        switch control {
        case .model:
            guard canChangeModel, chat.facts.model != nil else { return false }
            modelOpen = true
        case .usage:
            guard chat.facts.hasUsage else { return false }
            usageOpen = true
        case .settings: settingsOpen = true
        }
        return true
    }

    private func selectedCommand(in commands: [ChatCommand]) -> ChatCommand? {
        commands.first { $0.id == picked } ?? ChatCommandMatch.meant(by: chat.draft, in: commands)
    }

    private func moveCommand(by step: Int) -> Bool? {
        let commands = offered
        guard !commands.isEmpty else { return nil }
        let selected = selectedCommand(in: commands)?.id
        let index = commands.firstIndex { $0.id == selected } ?? (step > 0 ? -1 : commands.count)
        picked = commands[(index + step + commands.count) % commands.count].id
        return true
    }

    private func dismissCommands() -> Bool? {
        guard !offered.isEmpty else { return nil }
        closed = true
        return true
    }

    private func takeCommand() -> Bool? {
        guard let command = selectedCommand(in: offered) else { return nil }
        guard chat.draft != "/\(command.name)" else { return false }
        choose(command)
        return true
    }

    private func choose(_ command: ChatCommand) {
        guard chat.canWriteMessage, chat.quote == nil, !chat.literalDraft, chat.commands.contains(command) else { return }
        picked = nil
        if let control = command.opens, chat.attachments.isEmpty, open(control) {
            chat.draft = ""
        } else {
            chat.draft = "/\(command.name) "
            continueDraft()
            takeKeys()
        }
    }
}

public struct DraftAttachmentError: View {
    let attachments: DraftAttachments

    public init(_ attachments: DraftAttachments) {
        self.attachments = attachments
    }

    public var body: some View {
        if let refusal = attachments.refusal {
            let words = switch refusal {
            case .unreadable: Text("Kodosi cannot read this picture.", bundle: .module)
            case .full: Text("A message takes up to \(DraftAttachments.mostFiles) files, \(DraftAttachments.mostBytes >> 20) MB in all.", bundle: .module)
            case let .said(words): Text(verbatim: words)
            }
            ChatDockFailure(text: words)
        }
    }
}

private struct ChatDockFailure: View {
    @Environment(\.theme) private var theme
    let text: Text

    var body: some View {
        HStack(spacing: 7) {
            CautionDot()
            text.appTextStyle(.footnote).foregroundStyle(theme.colors.inkMuted).lineLimit(2)
        }
        .padding(.leading, 6)
        .transition(.opacity.animation(theme.motion.fade))
    }
}

public extension EnvironmentValues {
    /// The person works in this chat, so its message box takes what they type.
    @Entry var chatInUse = true
    /// A chat, a terminal or the launcher may take the keyboard by itself.
    @Entry var takesKeys = true
}
