import KodosiBridge
import KodosiDesign
import SwiftUI

struct TilingStage: View {
    static let edge: CGFloat = 6

    @Environment(AppDependencies.self) private var deps
    @Environment(\.theme) private var theme
    @Bindable var stage: StageState
    @State private var dropTarget: String?

    var body: some View {
        let listed = deps.sessions.ids
        let ids = stage.staged.filter(listed.contains)
        if ids.isEmpty {
            Group {
                if deps.stageAwaits { StageLoading() } else { StageOverview() }
            }
            .transition(.opacity)
            .onGeometryChange(for: CGSize.self, of: \.size) { size in
                stage.room = CGSize(width: size.width - 2 * Self.edge, height: size.height - 2 * Self.edge)
            }
        } else {
            let alone = stage.focused != nil || ids.count == 1
            let presented: (String) -> RuntimeSession? = { ids.contains($0) ? deps.session($0) : nil }
            let canvasSession = stage.canvas.flatMap(presented)
            let activeSession = canvasSession ?? stage.focused.flatMap(presented)
                ?? stage.selected.flatMap(presented) ?? ids.first.flatMap(deps.session)
            let place = deps.stageCanvasPlace
            CanvasStage(canvas: canvasSession, look: activeSession?.terminalLook ?? .dark, arrangement: $stage.canvasArrangement, always: alone,
                        chat: activeSession?.showsChat == true,
                        isFocused: canvasSession.map { stage.focused == $0.id } ?? false,
                        hide: place.hide)
            {
                tiles(ids, alone: alone).onGeometryChange(for: CGSize.self, of: \.size) { stage.room = $0 }
            }
            .padding(Self.edge)
            .environment(\.canvasPlace, CanvasPlace(open: canvasSession?.id, show: place.show, hide: place.hide))
            .animation(theme.motion.snappy, value: dropTarget)
        }
    }

    private func tiles(_ ids: [String], alone: Bool) -> some View {
        SessionTilesLayout {
            ForEach(ids, id: \.self) { id in
                let visible = stage.focused == nil || stage.focused == id
                OneSession(id) { session in
                    SessionTileView(session: session, isFocused: stage.focused == id)
                        .equatable()
                        .terminalScope(session.terminalLook)
                }
                .disabled(!visible)
                .layoutValue(key: SessionTileID.self, value: id)
                .layoutValue(key: SessionTileVisibility.self, value: visible)
                .opacity(visible ? 1 : 0).allowsHitTesting(visible).accessibilityHidden(!visible)
                .transaction(value: visible) { transaction in
                    transaction.animation = nil
                    transaction.disablesAnimations = true
                }
                .environment(\.terminalTileVisible, visible)
                .environment(\.terminalAlone, alone)
                .environment(\.chatTileCount, alone ? 1 : ids.count)
                .overlay {
                    RoundedRectangle(cornerRadius: Radius.tile, style: .continuous)
                        .strokeBorder(theme.colors.accent, lineWidth: 2)
                        .opacity(dropTarget == id ? 1 : 0)
                        .allowsHitTesting(false)
                }
                .dropDestination(for: SessionDrag.self) { items, _ in
                    guard let dragged = items.first?.sessionId else { return false }
                    return deps.place(dragged, at: id)
                } isTargeted: { targeted in
                    if targeted {
                        dropTarget = id
                    } else if dropTarget == id {
                        dropTarget = nil
                    }
                }
            }
        }
    }
}

private struct StageLoading: View {
    @State private var late = false

    var body: some View {
        Color.clear
            .overlay {
                if late { ProgressCaption(text: String(localized: "Loading")) }
            }
            .turns($late, to: true, after: .seconds(1))
    }
}

struct StageOverview: View {
    @Environment(AppDependencies.self) private var deps

    var body: some View {
        GeometryReader { proxy in
            AgentLauncher(centered: true, focus: deps.workbench.launcherFocus)
                .frame(maxWidth: .infinity)
                .padding(.horizontal, 24)
                .padding(.top, max(40, proxy.size.height / 2 - 150))
        }
    }
}
