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
    #if os(macOS)
        @Binding var focused: Bool
        @Binding var focusRequest: ComposerTextField.FocusRequest
        let selectChat: (() -> Void)?
        private static var activityMinimum: CGFloat { 48 }
        private static var questionMinimum: CGFloat { 112 }
    #else
        var focused: FocusState<Bool>.Binding
        @State private var editingReply: ChatTarget?
        private static var activityMinimum: CGFloat { 0 }
        private static var questionMinimum: CGFloat { 0 }
    #endif
    let modelKey: (_ model: String, _ effort: String?, _ open: Binding<Bool>) -> ModelKey
    let barKey: (_ named: Bool) -> BarKey
    let goOn: (() -> Void)?
    let showTerminal: () -> Void
    #if os(iOS)
        let find: () -> Void
    #endif
    let sent: () -> Void
    @State private var sends = 0
    @State private var selection: TextSelection?
    #if os(macOS)
        @State private var caretUTF16: Int?
        @State private var caretRequest: (utf16: Int, token: Int)?
        @State private var caretToken = 0
    #endif
    @State private var continues = false
    @State private var picked: String?
    @State private var modelOpen = false
    @State private var usageOpen = false
    @State private var settingsOpen = false
    @State private var talk = ChatTalk()
    @State private var mentioning = ProjectMentionCompletion()

    private var stops: Bool {
        chat.working && (!chat.unsent || chat.question?.body == .terminal)
    }

    private var suggestions: [ChatCommand] {
        guard chat.question == nil, chat.quote == nil, !chat.literalDraft else { return [] }
        return ChatCommandMatch.commands(chat.commands, for: chat.draft)
    }

    private var mentionCaret: String.Index? {
        #if os(macOS)
            caretUTF16.flatMap { ProjectMentions.index(utf16Offset: $0, in: chat.draft) } ?? chat.draft.endIndex
        #else
            ProjectMentionCompletion.caret(in: chat.draft, selection: selection)
        #endif
    }

    private var isFieldFocused: Bool {
        #if os(macOS)
            focused
        #else
            focused.wrappedValue
        #endif
    }

    private var inline: Bool {
        height == .compact && isFieldFocused
    }

    private var questionLimit: CGFloat {
        #if os(iOS)
            if height == .compact || isFieldFocused { return 176 }
        #endif
        return 320
    }

    private var mentionQuery: String? {
        #if os(macOS)
            mentioning.query(in: chat.draft, utf16Caret: caretUTF16 ?? chat.draft.utf16.count, focused: focused)
        #else
            mentioning.query(in: chat.draft, upTo: mentionCaret, focused: focused.wrappedValue)
        #endif
    }

    private func mentions(for query: String?) -> [ProjectMention] {
        guard let query else { return [] }
        return mentioning.suggestions(for: query, targets: chat.peers.map(ProjectMention.init(peer:)))
    }

    private var placeholder: String {
        if chat.question?.body == .terminal {
            return ""
        }
        return chat.question != nil ? String(localized: "Or say what to do instead", bundle: .module)
            : String(localized: "Message \(agent.label)", bundle: .module)
    }

    var body: some View {
        let ask = chat.question
        let away = chat.loaded && chat.state == .away
        let tasks = chat.tasks.contains { $0.state != .done } ? chat.tasks : []
        let helpers = chat.workingHelpers
        let waiting = chat.queued.filter { !$0.starting }
        let suggestions = suggestions
        let query = suggestions.isEmpty ? mentionQuery : nil
        let mentions = mentions(for: query)
        VStack(alignment: .leading, spacing: 8) {
            if !tasks.isEmpty || !helpers.isEmpty || !waiting.isEmpty {
                HeightLimit(ask == nil ? 220 : 88, minimum: Self.activityMinimum) {
                    ChatDockActivity(chat: chat, agent: agent, tasks: tasks, helpers: helpers, waiting: waiting, showTerminal: showTerminal)
                        .id(ObjectIdentifier(chat))
                }
            }
            if let ask {
                if !inline {
                    HeightLimit(questionLimit, minimum: Self.questionMinimum) {
                        ChatAskCard(chat: chat, ask: ask, agent: agent, showTerminal: showTerminal)
                            .id(ask.id).transition(AnyTransition.rise)
                            .disabled(!chat.canWrite)
                    }
                }
            } else if chat.pendingAnswers > 0 {
                ProgressCaption(text: String(localized: "Waiting for \(agent.label)", bundle: .module))
            } else if let goOn, !chat.working {
                Button(action: goOn) { Text("Continue", bundle: .module) }
                    .buttonStyle(.kodosi(.secondary, size: .small))
                    .accessibilityIdentifier("chat.continue")
                    .transition(AnyTransition.rise)
            }
            if let failure = chat.failure {
                HStack {
                    ChatDockFailure(text: Text(failure))
                    if chat.canReopen {
                        Button { chat.reopenIfNeeded() } label: { Text("Try again", bundle: .module) }
                            .buttonStyle(.kodosi(.secondary, size: .small))
                    }
                }
            } else if chat.unconfirmedAnswer != nil {
                ChatDockFailure(text: chat.linked
                    ? Text("Your answer was not confirmed. Check before sending again.", bundle: .module)
                    : Text("Reconnecting", bundle: .module))
            }
            if ask == nil {
                DraftAttachmentError(chat.attachments).accessibilityIdentifier("chat.refusal")
            }
            if away {
                Text("No agent runs in this session", bundle: .module)
                    .appTextStyle(.footnote).foregroundStyle(theme.colors.inkFaint)
                    .frame(maxWidth: .infinity).padding(.vertical, 10)
                    .accessibilityIdentifier("chat.away")
                    .transition(.opacity)
            } else {
                ComposerStack {
                    if !suggestions.isEmpty {
                        ChatCommandList(commands: suggestions, picked: $picked, choose: choose)
                            .transition(AnyTransition.rise.animation(theme.motion.snappy))
                    } else if !mentions.isEmpty {
                        ProjectMentionSuggestions(
                            suggestions: mentions, highlighted: mentioning.current(in: mentions), identifier: "chat.mention",
                            pick: mention, handOff: handOff,
                        )
                        .transition(AnyTransition.rise.animation(theme.motion.snappy))
                    }
                    ChatTalkArea(talk: talk, chat: chat, stop: stopTalking, edit: edit) { composer }
                        .layoutPriority(1)
                }
                .layoutPriority(1)
            }
        }
        .padding(.horizontal, 10).padding(.top, 4).padding(.bottom, 8)
        .chatColumn()
        .animation(theme.motion.spring, value: tasks.isEmpty)
        .animation(theme.motion.spring, value: helpers.map(\.id))
        .animation(theme.motion.spring, value: waiting.map(\.id))
        .animation(theme.motion.spring, value: ask?.id)
        .animation(theme.motion.fade, value: chat.state)
        .animation(theme.motion.fade, value: chat.failure)
        .animation(theme.motion.fade, value: chat.attachments.refusal)
        .animation(theme.motion.snappy, value: chat.attachments.pictures.map(\.id))
        .animation(theme.motion.snappy, value: chat.attachments.files.map(\.id))
        .animation(theme.motion.snappy, value: chat.attachments.preparing)
        .onChange(of: chat.draft) { _, _ in picked = nil }
        .onChange(of: query) { mentioning.queryChanged() }
        .onChange(of: chat.drafted) {
            #if os(macOS)
                caretToken += 1
                caretRequest = (chat.draft.utf16.count, caretToken)
                requestFocus()
            #else
                if focused.wrappedValue {
                    selection = TextSelection(insertionPoint: chat.draft.endIndex)
                } else {
                    continues = true
                    if takesKeys {
                        focused.wrappedValue = true
                    }
                }
            #endif
        }
        #if !os(macOS)
        .onChange(of: takesKeys) { _, allowed in
            if !allowed { focused.wrappedValue = false }
        }
        .onChange(of: chat.draftsRestored) {
            if chat.question == nil { selection = TextSelection(insertionPoint: chat.draft.endIndex) }
        }
        .onChange(of: focused.wrappedValue) { _, active in
            guard active, continues else { return }
            continues = false
            Task {
                if focused.wrappedValue { selection = TextSelection(insertionPoint: chat.draft.endIndex) }
            }
        }
        #endif
        .talking(talk, in: chat)
        .task { await talk.findAvailable() }
        #if os(iOS)
            .sensoryFeedback(.impact(weight: .light), trigger: sends + chat.pendingAnswers) { before, after in after > before }
            .onChange(of: ask?.id) { _, id in
                selection = nil
                if id != nil, !chat.typed || inline {
                    focused.wrappedValue = false
                }
            }
        #endif
    }

    private var composer: some View {
        VStack(alignment: .leading, spacing: 0) {
            if chat.question == nil, let quote = chat.quote {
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
            if chat.question == nil, !chat.attachments.isEmpty {
                ChatDraftFiles(chat.attachments, identifier: "chat").transition(AnyTransition.rise)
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
        .composerField(focused: isFieldFocused)
        .animation(theme.motion.hover, value: isFieldFocused)
        #if os(macOS)
            .dropDestination(for: String.self, isEnabled: chat.canWriteMessage && !focused) { words, _ in
                guard chat.canWriteMessage, words.count == 1, let text = words.first, !text.isEmpty else { return }
                chat.write(text)
            }
        #endif
    }

    private var field: some View {
        #if os(macOS)
            ComposerTextField(
                text: $chat.draft,
                placeholder: placeholder,
                enabled: chat.canCompose,
                maxLines: 8,
                identifier: "chat.input",
                isFocused: focused,
                focusRequest: focusRequest,
                caretRequest: caretRequest,
                onFocusChange: { isFocused in
                    if isFocused { selectChat?() }
                    if focused != isFocused {
                        focused = isFocused
                    }
                },
                onCaretChange: { caretUTF16 = $0 },
                onSubmit: { [send] in
                    if !complete() {
                        send()
                    }
                },
                onTab: { complete() },
                onMove: { move($0) == .handled },
                onEscape: { mentioning.dismiss(query: mentionQuery) },
            )
            .padding(.horizontal, 10).padding(.top, 7).padding(.bottom, 4)
        #else
            TextField(placeholder, text: $chat.draft, selection: $selection, axis: .vertical)
                .textFieldStyle(.plain)
                .tint(theme.colors.accent)
                .lineLimit(1 ... (inline ? 2 : 8))
                .appTextStyle(.body)
                .foregroundStyle(theme.colors.ink)
                .focused(focused)
                .task(id: editingReply) {
                    guard let reply = editingReply else { return }
                    editingReply = nil
                    if reply == chat.replyTarget { focused.wrappedValue = true }
                }
                .padding(.horizontal, 10).padding(.top, 7).padding(.bottom, 4)
                .disabled(!chat.canCompose)
                .onKeyPress(.return, phases: .down) { [send] press in
                    if press.modifiers.isDisjoint(with: [.shift, .option]) {
                        if !complete() {
                            send()
                        }
                    } else {
                        breakLine()
                    }
                    return .handled
                }
                .onKeyPress(.tab) { complete() ? .handled : .ignored }
                .onKeyPress(.upArrow) { move(-1) }
                .onKeyPress(.downArrow) { move(1) }
                .onKeyPress(.escape) {
                    mentioning.dismiss(query: mentionQuery) ? .handled : .ignored
                }
                .accessibilityIdentifier("chat.input")
        #endif
    }

    private var keys: some View {
        HStack(spacing: 4) {
            #if os(iOS)
                if inline, chat.question != nil {
                    IconButton(title: "Answer", bundle: .module, symbol: .ask, identifier: "chat.ask.show", size: 30) {
                        focused.wrappedValue = false
                    }
                }
            #endif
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
                SendKey(enabled: chat.sendable, action: send)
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

    private func startTalking() {
        guard !meetingUsesMicrophone else { return }
        #if os(macOS)
            selectChat?()
            focusRequest.request(false)
        #else
            focused.wrappedValue = false
        #endif
        talk.begin(in: chat, names: [agent.label] + names)
    }

    private func stopTalking() {
        Task {
            await talk.finish()
            #if os(macOS)
                requestFocus()
            #endif
        }
    }

    #if os(macOS)
        private func requestFocus() {
            if takesKeys { focusRequest.request(true) }
        }
    #endif

    private func edit() {
        talk.end()
        #if os(macOS)
            requestFocus()
        #else
            editingReply = chat.replyTarget
        #endif
    }

    private func breakLine() {
        var draft = chat.draft
        let range = ProjectMentionCompletion.bounds(in: draft, selection: selection)
        let offset = draft.distance(from: draft.startIndex, to: range.lowerBound)
        draft.replaceSubrange(range, with: "\n")
        chat.draft = draft
        selection = TextSelection(insertionPoint: draft.index(draft.startIndex, offsetBy: offset + 1))
    }

    private var send: () -> Void {
        let target = chat.replyTarget
        return {
            guard talk.phase == .off, let target, target == chat.replyTarget, chat.sendable else { return }
            submit()
        }
    }

    private func submit() {
        if let control = chat.control(of: chat.draft), open(control) {
            selection = nil
            chat.draft = ""
            return
        }
        selection = nil
        guard chat.submit() else { return }
        didSend()
    }

    private func didSend() {
        mentioning.sent()
        sends += 1
        sent()
        if width == .compact {
            #if os(macOS)
                focusRequest.request(false)
            #else
                focused.wrappedValue = false
            #endif
        }
    }

    private func mention(_ target: ProjectMention) {
        guard let caret = mentionCaret else { return }
        let pick = ProjectMentions.completion(in: chat.draft, at: caret, with: target)
        chat.draft = pick.text
        #if os(macOS)
            caretToken += 1
            caretRequest = (pick.utf16Offset, caretToken)
            requestFocus()
        #else
            selection = TextSelection(insertionPoint: chat.draft.index(chat.draft.startIndex, offsetBy: pick.offset))
            focused.wrappedValue = true
        #endif
        let pickedIndex = chat.draft.index(chat.draft.startIndex, offsetBy: pick.offset)
        _ = mentioning.dismiss(query: ProjectMentions.query(in: chat.draft, upTo: pickedIndex))
    }

    private func handOff(_ target: ProjectMention) {
        guard let peer = chat.peers.first(where: { $0.terminal == target.id }),
              let caret = mentionCaret, chat.handOff(peer) else { return }
        let lower = chat.draft.index(caret, offsetBy: -42, limitedBy: chat.draft.startIndex) ?? chat.draft.startIndex
        if let at = chat.draft[lower ..< caret].lastIndex(of: "@") {
            chat.draft.removeSubrange(at ..< caret)
        }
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

    private func move(_ step: Int) -> KeyPress.Result {
        let suggestions = suggestions
        let count = suggestions.count
        guard count > 0 else {
            return mentioning.move(by: step, in: mentions(for: mentionQuery)) ? .handled : .ignored
        }
        let index = suggestions.firstIndex { $0.id == picked } ?? 0
        picked = suggestions[(index + step + count) % count].id
        return .handled
    }

    private func complete() -> Bool {
        let suggestions = suggestions
        guard !suggestions.isEmpty else {
            guard let target = mentioning.current(in: mentions(for: mentionQuery)) else { return false }
            mention(target)
            return true
        }
        let command = suggestions.first { $0.id == picked } ?? suggestions[0]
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
            let draft = "/\(command.name) "
            chat.draft = draft
            #if os(macOS)
                caretToken += 1
                caretRequest = (draft.utf16.count, caretToken)
                requestFocus()
            #else
                selection = TextSelection(insertionPoint: draft.endIndex)
                focused.wrappedValue = true
            #endif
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
            Circle().fill(theme.colors.caution).frame(width: 6, height: 6).accessibilityHidden(true)
            text.appTextStyle(.footnote).foregroundStyle(theme.colors.inkMuted).lineLimit(2)
        }
        .padding(.leading, 6)
        .transition(.opacity)
    }
}

public extension EnvironmentValues {
    /// The person works in this chat, so its message box takes what they type.
    @Entry var chatInUse = true
    /// A chat, a terminal or the launcher may take the keyboard by itself.
    @Entry var takesKeys = true
}
