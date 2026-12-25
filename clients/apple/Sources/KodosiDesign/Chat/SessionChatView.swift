import KodosiBridge
import KodosiLinks
import SwiftUI

public struct SessionChatView<ModelKey: View, BarKey: View>: View {
    @Environment(\.theme) private var theme
    @Environment(\.onScreen) private var onScreen
    let chat: SessionChat
    let agent: AgentKind
    let me: String?
    let otherComputer: String?
    let canvas: KodosiBridge.Canvas?
    let openCanvas: ((CanvasShown) -> Void)?
    let names: [String]
    let keys: Int?
    let canChangeModel: Bool
    let openSession: ((String) -> Void)?
    let selectChat: (() -> Void)?
    let goOn: (() -> Void)?
    let showTerminal: () -> Void
    let modelKey: (_ facts: ChatFacts, _ open: Binding<Bool>) -> ModelKey
    let barKey: (_ named: Bool) -> BarKey
    let findingBinding: Binding<Bool>?
    #if os(macOS)
        @Environment(\.takesKeys) private var takesKeys
        @State private var focused = false
        @State private var focusRequest = ComposerTextField.FocusRequest()
    #else
        @BoxFocus private var box
    #endif
    @State private var wantsNextTurn = false
    @State private var opened: ChatPictureOpening?
    @State private var refocus = false
    @State private var localFinding = false

    private var finding: Binding<Bool> {
        findingBinding ?? $localFinding
    }

    public init(
        chat: SessionChat, agent: AgentKind, me: String?, otherComputer: String?, canvas: KodosiBridge.Canvas? = nil,
        openCanvas: ((CanvasShown) -> Void)? = nil, names: [String] = [], keys: Int? = nil,
        canChangeModel: Bool, openSession: ((String) -> Void)? = nil, selectChat: (() -> Void)? = nil, goOn: (() -> Void)? = nil,
        finding: Binding<Bool>? = nil,
        showTerminal: @escaping () -> Void,
        @ContentBuilder modelKey: @escaping (_ facts: ChatFacts, _ open: Binding<Bool>) -> ModelKey,
        @ContentBuilder barKey: @escaping (_ named: Bool) -> BarKey = { _ in EmptyView() },
    ) {
        self.chat = chat
        self.agent = agent
        self.me = me
        self.otherComputer = otherComputer
        self.canvas = canvas
        self.openCanvas = openCanvas
        self.names = names
        self.keys = keys
        self.canChangeModel = canChangeModel
        self.openSession = openSession
        self.selectChat = selectChat
        self.goOn = goOn
        findingBinding = finding
        self.showTerminal = showTerminal
        self.modelKey = modelKey
        self.barKey = barKey
    }

    private var writer: AgentKind {
        chat.facts.agent.flatMap(AgentKind.init(rawValue:)) ?? agent
    }

    private var thread: some View {
        ChatThread(chat: chat, agent: writer, me: me, wantsNextTurn: $wantsNextTurn, finding: finding)
            .id(chat.destination)
    }

    private var dock: some View {
        #if os(macOS)
            ChatDock(chat: chat, agent: writer, names: names, canChangeModel: canChangeModel, focus: focus, selectChat: selectChat,
                     modelKey: modelKey, barKey: barKey, goOn: goOn, showTerminal: showTerminal, sent: sent)
        #else
            ChatDock(chat: chat, agent: writer, names: names, canChangeModel: canChangeModel, focus: focus, modelKey: modelKey,
                     barKey: barKey, goOn: goOn, showTerminal: showTerminal, find: { finding.wrappedValue.toggle() }, sent: sent)
        #endif
    }

    private var focus: MessageFocus {
        #if os(macOS)
            let focused = Binding(get: { focused }, set: { isFocused in
                if isFocused { selectChat?() }
                focused = isFocused
            })
            return MessageFocus(focused, request: $focusRequest)
        #else
            return box
        #endif
    }

    private func sent() {
        if !chat.working, chat.queued.isEmpty {
            wantsNextTurn = true
        }
    }

    public var body: some View {
        let chatCanvas = ChatCanvas(canvas: canvas, open: openCanvas)
        Group {
            #if os(macOS)
                GeometryReader { tile in
                    let room = tile.size.height - min(72, tile.size.height / 4)
                    VStack(spacing: 0) {
                        thread
                        // In a stacked tile even the smallest question and draft can exceed the available height.
                        SteadyScrollView(upTo: room) {
                            HeightLimit(room) { dock }
                        }
                        .defaultScrollAnchor(.bottom)
                        .scrollBounceBehavior(.basedOnSize)
                        .layoutPriority(1)
                    }
                }
            #else
                VStack(spacing: 0) {
                    thread
                    dock.layoutPriority(1)
                }
            #endif
        }
        .background(theme.colors.chat)
        .environment(\.theme, onScreen ? theme : theme.reducingMotion(true))
        .takesFiles(chat.attachments, enabled: chat.canWriteMessage)
        .environment(\.chatPictures, ChatPictureShow(chat: chat, open: openPicture))
        .environment(\.chatCanvas, chatCanvas)
        .environment(\.chatDraft, chat)
        .environment(\.messageBox, chat)
        .environment(\.chatSessionOpener, openSession.map(ChatSessionOpener.init(open:)))
        .showsPictures(of: chat, opened: $opened, close: closePicture)
        .environment(\.proseFolder, chat.facts.folder)
        .environment(\.proseShown, openCanvas == nil ? [] : canvas?.items.map(\.key) ?? [])
        .environment(\.openURL, OpenURLAction { url in
            if let session = ProjectMentions.terminalId(in: url) {
                openSession?(session)
                return .handled
            }
            let link = url.written
            if let show = chatCanvas.action(for: link) {
                show()
                return .handled
            }
            return ClickedLink(link, otherComputer: otherComputer).openFromMessage()
        })
        .task(id: ObjectIdentifier(chat)) { await chat.watch() }
        #if os(macOS)
            .onChange(of: takesKeys) { _, allowed in
                if !allowed { focus.leave() }
            }
            // The box has the keyboard before the chat is connected. What was typed until then comes now.
            .onChange(of: chat.canWrite) { _, connected in
                if connected, focused { selectChat?() }
            }
            .onChange(of: finding.wrappedValue) { _, open in
                if !open, takesKeys, chat.canCompose, opened == nil { focus.take() }
            }
        #endif
            .onChange(of: chat.destination) { previous, _ in
                guard !previous.isEmpty else { return }
                finding.wrappedValue = false
                wantsNextTurn = false
                if opened != nil {
                    refocus = false
                    closePicture()
                }
            }
            .task(id: chat.canCompose ? keys : nil) {
                guard keys != nil, chat.canCompose, !finding.wrappedValue, opened == nil, !Task.isCancelled else { return }
                #if os(macOS)
                    guard takesKeys else { return }
                    // A box that has the keyboard already answers like one that takes it.
                    if focused { selectChat?() }
                #endif
                focus.take()
            }
            .accessibilityElement(children: .contain)
            .accessibilityIdentifier("chat")
    }

    private func openPicture(_ picture: ChatPicture) {
        guard opened == nil, !picture.name.isEmpty else { return }
        refocus = focus.isFocused
        focus.leave()
        withTransaction(\.disablesAnimations, true) { opened = ChatPictureOpening(name: picture.name) }
    }

    private func closePicture() {
        withTransaction(\.disablesAnimations, true) { opened = nil }
        if refocus, chat.canCompose, !finding.wrappedValue {
            refocus = false
            #if os(macOS)
                guard takesKeys else { return }
            #endif
            focus.take()
        }
    }
}

public enum ChatSymbol {
    public static let mention = KodosiIcon.at
    public static let handOff = KodosiIcon.turn
}

public struct SessionFaceSwitch: View {
    @Binding var face: SessionFace
    let identifier: String

    public init(face: Binding<SessionFace>, identifier: String) {
        _face = face
        self.identifier = identifier
    }

    public var body: some View {
        SegmentedPill(
            selection: $face, options: [SessionFace.terminal, .chat].map { SegmentOption(value: $0, title: $0.label, symbol: $0.symbol) },
            compact: true, symbolic: true, identifier: identifier,
        )
    }
}
