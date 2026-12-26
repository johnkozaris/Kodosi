import KodosiApp
import KodosiBridge
import KodosiDesign
import KodosiLinks
import KodosiTerminal
import KodosiTerminalSessions
import SwiftUI

/// What a session shows: its chat, its terminal, or why there is neither, with the notes about it on top.
struct SessionStage: View {
    @Environment(AppModel.self) private var model
    @Environment(\.theme) private var theme
    @Environment(\.dismiss) private var dismiss
    @Environment(\.openRoute) private var openRoute
    @Environment(\.takesKeys) private var takesKeys
    @Bindable var controller: SessionController
    /// The person types in this session, and not in a message to its terminal.
    let wantsKeys: Bool

    var body: some View {
        let session = controller.session
        ZStack {
            if let session {
                content(of: session)
            } else if !controller.ending {
                SessionGone { dismiss() }
            }
        }
        .frame(maxWidth: .infinity, maxHeight: .infinity)
        .sessionTile(shown: !controller.showsChat && !(session == nil && controller.ending))
        .overlay(alignment: .top) { notes(on: session) }
        .overlay(alignment: .bottomTrailing) { file(from: session) }
        .terminalScope(look)
    }

    private var look: TerminalLook {
        guard let session = controller.session, !controller.showsChat else {
            return theme.isDark ? .dark : .light
        }
        return session.terminalLook
    }

    private func content(of session: RuntimeSession) -> some View {
        let terminal = controller.terminal
        let cover = controller.showsChat ? nil
            : SessionCover.of(session, in: model, opening: controller.opening, failure: controller.openFailure, render: terminal?.state)
        return ZStack {
            if controller.showsChat {
                chat(of: session).transition(.identity)
            }
            if let terminal {
                screen(of: terminal, in: session).transition(.identity)
            }
            if let cover {
                SessionCoverCard(cover, of: session, identifier: "terminal", connect: controller.open, retry: controller.retry)
                    .clipShape(RoundedRectangle(cornerRadius: Radius.tile, style: .continuous))
                    .transition(.opacity)
            }
        }
        .animation(theme.motion.fade, value: cover)
    }

    @ContentBuilder
    private func chat(of session: RuntimeSession) -> some View {
        if session.showsChatProgress {
            ProgressCaption(text: session.startingChat == true ? String(localized: "Starting…") : session.statusLabel)
        } else {
            let chat = model.sessions.chats.chat(session.id)
            SessionChatView(
                chat: chat, agent: session.agent, me: model.account.userId, links: links(of: session),
                canvas: session.canvas, openCanvas: { controller.openCanvas(on: $0) },
                names: [session.name, session.projectName, session.folderName].compactMap(\.self),
                keys: wantsKeys && session.canControl && controller.typeAhead.session == nil ? 0 : nil,
                canChangeModel: session.changesAgent, openSession: open,
                goOn: session.offersContinue ? { controller.goOn() } : nil, finding: $controller.finding,
            ) {
                controller.face = .terminal
            } modelKey: { facts, open in
                ChatModelMenu(session: session, facts: facts, open: open)
            }
            .environment(\.takesKeys, takesKeys && !controller.covered)
            .onChange(of: session.isConnected) { _, connected in
                if connected { chat.reopenIfNeeded() }
            }
        }
    }

    private func screen(of terminal: LiveTerminal, in session: RuntimeSession) -> some View {
        let free = takesKeys && !controller.covered && controller.allowsKeyboard
        return TerminalRowsFrame(renderer: terminal.renderer, rows: terminal.reflow.rows) { viewportHeight in
            TerminalRendererView(
                session: terminal.renderer,
                viewportHeight: viewportHeight,
                sessionName: session.name,
                accessibilityIdentifier: "terminal.surface",
                shouldFocus: wantsKeys && controller.canType && controller.typeAhead.session == nil,
                allowsFocus: free,
                allowsInput: controller.canType,
                asksBeforeClipboardRead: !session.isOwner,
                links: links(of: session),
                isSurfaceVisible: controller.watching && terminal.state == .rendered,
                onFocusChange: { focused in
                    controller.keyboard.terminalFocused(focused, allowed: free)
                    if focused { controller.focusTerminal() }
                },
                onTap: controller.tapped,
            )
        }
        .onDisappear { controller.keyboard.terminalGone() }
        .padding(5)
        .id(terminal.connection.view)
    }

    private func links(of session: RuntimeSession) -> SessionLinks {
        model.links(of: session) { controller.canvasOpen = true }
    }

    private func notes(on session: RuntimeSession?) -> some View {
        let waits = session.map(waitsForConnection) ?? false
        return VStack(spacing: 8) {
            if let session, session.isConnected, session.unreachable {
                HStack(spacing: 10) {
                    Text("Offline").appTextStyle(.footnote).foregroundStyle(theme.colors.caution)
                    Button("Try again", action: model.account.retryConnection)
                        .buttonStyle(.kodosi(.tinted, size: .small))
                        .accessibilityIdentifier("terminal.header.retry")
                }
                .padding(.leading, 14).padding(.trailing, 6).padding(.vertical, 6)
                .raisedCapsule(fill: theme.colors.lifted, elevation: .floating)
            } else if waits {
                ReconnectingNotice(identifier: "terminal.reconnecting")
            }
            if let note = controller.live?.sizeNote, session?.isConnected == true, !controller.chatting {
                TerminalSizeNote(note: note, resize: controller.resizeHere)
                    .transition(.move(edge: .top).combined(with: .opacity))
            }
            CanvasBanner(session: session, seen: controller.watching && !model.lock.locked, open: $controller.canvasOpen)
        }
        .padding(8)
        .animation(theme.motion.spring, value: waits)
        .animation(theme.motion.soft, value: controller.live?.sizeNote)
    }

    private func waitsForConnection(_ session: RuntimeSession) -> Bool {
        if controller.showsChat { return session.waitsForConnection || !session.isConnected }
        return session.waitsForConnection && controller.live?.state == .rendered
    }

    private func file(from session: RuntimeSession?) -> some View {
        ZStack {
            if let file = controller.live?.file, let computer = session?.otherComputer {
                FileNotice(name: file.name, computer: computer, fraction: file.fraction, arrived: file.arrived)
                    .padding(10)
                    .transition(.opacity.combined(with: .offset(y: 8)))
                    .allowsHitTesting(false)
            }
        }
        .animation(theme.motion.spring, value: controller.live?.file == nil)
    }

    private func open(_ id: String) {
        if model.sessions.session(id) != nil {
            openRoute(SessionRoute(sessionId: id))
        } else {
            model.show(String(localized: "This session is no longer available."))
        }
    }
}

private struct ChatModelMenu: View {
    @Environment(AppModel.self) private var model
    let session: RuntimeSession
    let facts: ChatFacts
    @Binding var open: Bool

    var body: some View {
        let launcher = model.launcher(of: session)
        let face = ChatModelFace(facts: facts, models: launcher?.agent(session.agent.rawValue)?.models, opens: session.changesAgent)
        if let controls = AgentControls(session, launcher: launcher) {
            Button { open = true } label: { face }
                .buttonStyle(.factKey(open: open, boxed: true))
                .loadsAgentModels(of: session)
                .factSheet(Text("Model"), isPresented: $open, detents: [.medium, .large], identifier: "chat.model") {
                    ScrollView {
                        LiveAgentRows(controls: controls).padding(20)
                    }
                }
                .accessibilityLabel(Text("Model"))
                .accessibilityValue(Text(verbatim: face.spoken))
                .accessibilityIdentifier("terminal.chat.model")
        } else {
            face.factKey()
        }
    }
}
