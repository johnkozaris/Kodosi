import AppKit
import KodosiDesign
import KodosiLinks
import KodosiTerminal
import KodosiTerminalSessions
import SwiftUI

extension EnvironmentValues {
    @Entry var terminalInteractionEnabled: Bool = true
    @Entry var terminalStageVisible: Bool = true
    @Entry var terminalTileVisible: Bool = true
    @Entry var terminalAlone: Bool = false
    @Entry var terminalJoined: Bool = false
    @Entry var canvasBeside: Bool = false
    @Entry var tileRadius: CGFloat = Radius.tile
}

struct TerminalSurfaceWrapper: View {
    let renderer: TerminalRendererSession
    let sessionId: String
    let sessionName: String
    let connection: TerminalConnection
    let isFocused: Bool
    let focusRequest: Int
    let picks: Int
    let allowsInput: Bool
    let asksBeforeClipboardRead: Bool
    let links: SessionLinks
    let isSurfaceVisible: Bool
    let onFocus: () -> Void
    /// `returning` says that the terminal takes keys again without the person choosing it.
    let onFocusChange: (_ focused: Bool, _ returning: Bool) -> Void
    @Environment(\.theme) private var theme
    @Environment(\.terminalTileVisible) private var tileVisible
    @Environment(\.terminalStageVisible) private var stageVisible
    @Environment(\.terminalInteractionEnabled) private var terminalInteractionEnabled
    @Environment(\.takesKeys) private var takesKeys
    @State private var view = UUID()

    private var interactionAllowed: Bool {
        terminalInteractionEnabled && stageVisible && tileVisible
    }

    private var inputAllowed: Bool {
        interactionAllowed && allowsInput && isSurfaceVisible
    }

    var body: some View {
        TerminalRendererView(
            session: renderer,
            sessionName: sessionName,
            accessibilityIdentifier: "\(AccessibilityIdentifier.stageSession(sessionId)).terminal",
            shouldFocus: isFocused && interactionAllowed,
            focusRequest: focusRequest,
            picks: picks,
            takesFocus: takesKeys,
            allowsFocus: interactionAllowed && isSurfaceVisible,
            allowsInput: inputAllowed,
            asksBeforeClipboardRead: asksBeforeClipboardRead,
            links: links,
            isSurfaceVisible: isSurfaceVisible && stageVisible && tileVisible,
            onFocus: onFocus,
            onFocusChange: onFocusChange,
        )
        .background(theme.colors.terminal)
        .onChange(of: inputAllowed, initial: true) { _, enabled in
            connection.allowInput(enabled, by: view)
            onFocusChange(enabled && renderer.hasKeyboardInUse, true)
        }
        .onDisappear {
            connection.allowInput(false, by: view)
        }
    }
}
