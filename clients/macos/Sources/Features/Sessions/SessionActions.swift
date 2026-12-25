import KodosiBridge
import KodosiDesign
import SwiftUI

/// The session's menu: its work first (find, the branch's changes), then its place on the stage and who it is
/// shared with.
struct SessionActions: View {
    @Environment(AppDependencies.self) private var deps
    @Environment(\.theme) private var theme
    @Environment(\.canvasPlace) private var canvasPlace
    let session: RuntimeSession
    let stageId: String
    let isFocused: Bool
    let projectEmbedded: Bool
    let canvasWide: Bool
    let widen: ((Bool) -> Void)?
    var find: (() -> Void)?
    @State private var open = false
    @State private var hovered = false

    var body: some View {
        Button { open.toggle() } label: {
            IconButtonFace(symbol: .more, size: 26, hovered: hovered, open: open)
        }
        .buttonStyle(PressScaleStyle(scale: 0.9))
        .onHover { hovered = $0 }
        .animation(theme.motion.hover, value: hovered)
        .animation(theme.motion.snappy, value: open)
        .help("Actions")
        .accessibilityLabel(Text("Actions"))
        .accessibilityIdentifier("\(stageId).actions")
        .kodosiPopover(isPresented: $open, arrowEdge: .bottom, alignment: .trailing) { menu.chromeScope() }
        .background {
            Color.clear.kodosiPopover(isPresented: Binding(get: { deps.workbench.overlay == .share(session.id) }, set: {
                if !$0 {
                    deps.workbench.close(.share(session.id))
                }
            })) {
                SessionSharingPopover(sessionId: session.id).chromeScope()
            }
        }
    }

    private var menu: some View {
        VStack(alignment: .leading, spacing: 2) {
            if let find {
                PanelMenuRow(Text("Find in chat"), icon: .search, identifier: "\(stageId).find", action: find)
            }
            if session.changes != nil {
                PanelMenuRow(Text(BranchChangesKey.title), icon: .diff, identifier: "\(stageId).showChanges") {
                    canvasPlace.showChanges(of: session, using: deps)
                }
            }
            if find != nil || session.changes != nil {
                PanelMenuDivider()
            }
            PanelMenuRow(Text("Minimize"), icon: .minimize, identifier: "\(stageId).minimize") {
                deps.stage.dismiss(session.id)
            }
            if !projectEmbedded {
                PanelMenuRow(Text(isFocused ? "Show all" : "Zoom"),
                             icon: isFocused ? .shrink : .expand,
                             identifier: "\(stageId).focus")
                {
                    deps.stage.toggleFocus(session.id)
                }
            }
            if let widen {
                PanelMenuRow(Text(canvasWide ? "Side by side" : "More room for the canvas"), icon: .canvas,
                             identifier: "\(stageId).canvasWide")
                {
                    widen(!canvasWide)
                }
            }
            if session.isOwner {
                PanelMenuRow(Text("Share…"), icon: .share, identifier: "\(stageId).share") {
                    deps.workbench.overlay = .share(session.id)
                }
            }
            PanelMenuRow(Text("Details"), icon: .info, identifier: "\(stageId).details") {
                deps.workbench.overlay = .details(session.id)
            }
            if session.isOwner, session.projectId != nil {
                PanelMenuRow(Text("Remove from project"), icon: .leave,
                             identifier: "\(stageId).removeFromProject", destructive: true)
                {
                    deps.commands.attempt {
                        try await deps.removeFromProject(session)
                    }
                }
            }
        }
        .padding(6).panelMenuWidth(220)
    }
}

@MainActor
extension CanvasPlace {
    func showChanges(of session: RuntimeSession, using deps: AppDependencies) {
        show(session, .files)
        deps.sessions.showChanges(session)
    }
}
