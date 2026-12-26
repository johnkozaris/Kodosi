import GameController
import KodosiBridge
import KodosiDesign
import KodosiTerminalSessions
import SwiftUI

struct SessionScreen: View {
    @Environment(AppModel.self) private var model
    let sessionId: String

    var body: some View {
        SessionScreenContent(sessionId: sessionId, in: model)
            .id(sessionId)
            .onDisappear { model.push.askOnce() }
    }
}

/// What the terminal of a session has to hear of when it changes.
private struct TerminalTerms: Equatable {
    let connected: Bool
    let canControl: Bool
    let incarnation: String?
    let rendered: Bool
    let chatting: Bool
    let locked: Bool
    let replacement: String?
}

private struct SessionScreenContent: View {
    @Environment(AppModel.self) private var model
    @Environment(\.theme) private var theme
    @Environment(\.scenePhase) private var scenePhase
    @Environment(\.dismiss) private var dismiss
    @Environment(\.takesKeys) private var takesKeys
    @Environment(\.verticalSizeClass) private var verticalSizeClass
    @Environment(\.wideLayout) private var wide
    @State private var controller: SessionController
    @FocusState private var composing: Bool

    init(sessionId: String, in model: AppModel) {
        _controller = State(initialValue: SessionController(sessionId: sessionId, visits: model.visits, lock: model.lock))
    }

    private var compact: Bool {
        verticalSizeClass == .compact
    }

    /// Nothing covers the session, and a hardware keyboard or the person's tap says that they type here.
    private var wantsKeys: Bool {
        takesKeys && controller.watching && !controller.covered && !model.lock.locked
            && controller.keyboard.focusesTerminal(composing: composing)
    }

    private var terms: TerminalTerms {
        let session = controller.session
        return TerminalTerms(
            connected: session?.isConnected == true,
            canControl: session?.canControl == true,
            incarnation: session?.incarnationId,
            rendered: controller.live?.state == .rendered,
            chatting: controller.chatting,
            locked: model.lock.locked,
            replacement: controller.replacement?.id,
        )
    }

    var body: some View {
        screen
            .onAppear {
                controller.appear(active: scenePhase == .active)
                if wantsKeys, !controller.takesKeys { controller.typeAhead.hold(for: controller.sessionId) }
                ScreenAwake.sessionShown()
            }
            .onDisappear {
                controller.disappear()
                ScreenAwake.sessionGone()
            }
            .onChange(of: scenePhase) { _, phase in controller.setActive(phase == .active) }
            .onChange(of: terms) { controller.refresh() }
            .onChange(of: model.lock.locked) { _, locked in
                if !locked, !controller.canvasOpen, controller.keyboard.input(composing: false) == .composing { composing = true }
            }
            .onChange(of: composing) { _, focused in
                if !focused { controller.keyboard.composerClosed(locked: model.lock.locked) }
            }
            .onChange(of: wantsKeys) { _, wants in
                if !wants { controller.typeAhead.drop() }
            }
            .onChange(of: controller.takesKeys) { _, takes in
                if takes {
                    controller.takeHeldKeys()
                } else if wantsKeys, controller.keyboard.hardware, !controller.chatting {
                    controller.typeAhead.lose(for: controller.sessionId)
                }
            }
            .onChange(of: controller.session?.hidden != false) { _, gone in
                if gone, controller.ending { dismiss() }
            }
            .onReceive(NotificationCenter.default.publisher(for: .GCKeyboardDidConnect)) { _ in controller.keyboard.hardwareChanged(true) }
            .onReceive(NotificationCenter.default.publisher(for: .GCKeyboardDidDisconnect)) { _ in
                controller.keyboard.hardwareChanged(GCKeyboard.coalesced != nil)
            }
            .sensoryFeedback(.selection, trigger: controller.presses)
            .sensoryFeedback(.impact(flexibility: .solid), trigger: controller.sent)
            .sensoryFeedback(.warning, trigger: controller.session?.needsUser == true) { old, new in !old && new }
    }

    private var screen: some View {
        let session = controller.session
        let input = controller.keyboard.input(composing: composing)
        let header = input.showsHeader(compact: compact) || controller.chatting
        return VStack(spacing: 0) {
            SessionStage(controller: controller, wantsKeys: wantsKeys)
                .padding(.horizontal, controller.chatting ? 0 : compact ? 6 : 10)
                .padding(.top, header ? 6 : 2)
                .padding(.bottom, session == nil || controller.chatting ? 10 : 0)
            if let session, session.window != nil {
                DesktopStrip(DesktopTools(session, store: model.canvas)).padding(.horizontal, 8)
            }
            if let session, !controller.chatting {
                TerminalControls(controller: controller, session: session, input: input, compact: compact, composing: $composing)
                    .terminalScope(session.terminalLook)
            }
        }
        .background(theme.colors.surface)
        .background {
            if controller.typeAhead.session != nil {
                KeyHolder(typeAhead: controller.typeAhead) { controller.type([$0]) }.frame(width: 0, height: 0).accessibilityHidden(true)
            }
        }
        .toolbar(header ? .visible : .hidden, for: .navigationBar)
        .navigationBarTitleDisplayMode(.inline)
        .toolbar {
            if let session {
                SessionBar(controller: controller, session: session, system: model.power.system(of: session.hostDeviceId),
                           viewers: model.viewers(of: session), canvas: model.canvas, wide: wide)
            }
        }
        .toolbarVisibility(.hidden, for: .tabBar)
        .modifier(CanvasFilePicker(isPresented: $controller.addingFile, session: session) { controller.canvasOpen = true })
        .sessionPrompts($controller.prompt) { controller.noteEnding() }
        .sheet(isPresented: $controller.sharing) {
            SessionSharingSheet(sessionId: controller.sessionId)
        }
        .fullScreenCover(isPresented: $controller.canvasOpen) {
            CanvasScreen(sessionId: controller.sessionId)
        }
    }
}
