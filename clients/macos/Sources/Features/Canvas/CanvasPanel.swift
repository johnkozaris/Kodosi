import AppKit
import KodosiBridge
import KodosiDesign
import SwiftUI

struct CanvasPanel: View {
    @Environment(AppDependencies.self) private var deps
    @Environment(\.theme) private var theme
    @Environment(\.canvasPlace) private var place
    @Environment(\.tileRadius) private var radius
    let session: RuntimeSession
    let look: TerminalLook
    let wide: Bool
    var isFocused = false
    var projectEmbedded = false
    @Binding var marking: Bool
    let widen: ((Bool) -> Void)?
    let hide: () -> Void
    @State private var hover = TileHover()
    @State private var revealed = false

    var body: some View {
        let shown = revealed || theme.motion.reduced
        VStack(spacing: 0) {
            header(shown: shown)
            CanvasContent(session: session, marking: $marking, add: addFile, show: show, save: save, asked: asked, close: hide)
                .dropDestination(for: URL.self) { urls, _ in
                    let files = urls.filter(\.isFileURL)
                    guard !files.isEmpty else { return false }
                    deps.add(files, to: session)
                    place.show(session, .files)
                    return true
                }
                .background(theme.colors.sheet)
                .clipShape(RoundedRectangle(cornerRadius: max(Radius.sm, radius - 5), style: .continuous))
                .chromeScope()
                .padding(.top, 3).padding([.horizontal, .bottom], 5)
                .opacity(shown ? 1 : 0)
                .offset(x: shown ? 0 : 8)
                .animation(theme.motion.snappy, value: revealed)
        }
        .terminalScope(look)
        .onAppear {
            revealed = true
        }
        .onChange(of: marking) { _, marking in
            // The note of Markup had the keyboard until now.
            guard !marking else { return }
            if session.isDosi { deps.workbench.askDosi() } else { deps.stage.returnKeys() }
        }
        .onHover { inside in withAnimation(theme.motion.hover) { hover.inside = inside } }
        .accessibilityElement(children: .contain)
        .accessibilityIdentifier("canvas.\(AccessibilityIdentifier.token(session.id))")
    }

    /// One header for a session's canvas and for Dosi's: whose canvas it is where it covers the session, the
    /// switch, and at the end the canvas key and the session's own keys.
    private func header(shown: Bool) -> some View {
        HStack(spacing: 6) {
            HStack(spacing: 8) {
                if wide, !session.isDosi {
                    AgentMark(session: session, size: 20, activity: session.mark(rested: .awake))
                    Text(session.name).appTextStyle(.subhead).foregroundStyle(theme.colors.ink)
                        .lineLimit(1).frame(maxWidth: 160, alignment: .leading).fixedSize()
                }
                CanvasSwitch(session: session, store: deps.canvas, chosen: deps.canvas.current(session)?.section, named: true,
                             identifier: session.isDosi ? "canvas.key" : "\(AccessibilityIdentifier.stageSession(session.id)).canvas")
                {
                    show($0)
                }
                if session.isDosi, deps.dosi.canvases.count > 1 {
                    DosiCanvasComputer(canvas: session)
                }
            }
            .opacity(shown ? 1 : 0)
            .animation(theme.motion.snappy, value: revealed)
            .layoutPriority(1)
            Color.clear.frame(minWidth: 6, maxWidth: .infinity).titleBarGap()
            CanvasMarkupKey(session: session, marking: $marking, size: 26)
            if session.isDosi {
                DosiCanvasHideButton(hover: hover, hide: hide)
            } else {
                SessionTileTrailingControls(
                    session: session, isFocused: isFocused, projectEmbedded: projectEmbedded,
                    showsActions: true, isClosing: false, canvasWide: wide, widen: widen,
                    find: session.showsChat && !session.showsChatProgress ? {
                        if wide {
                            uncover()
                        }
                        deps.workbench.request = .find(.session(session.id))
                    } : nil,
                ) {
                    deps.workbench.request = .close(session.id)
                }
            }
        }
        .padding(.leading, wide ? 7 : 7 + CanvasBody.clearance).padding(.trailing, 6).frame(height: CanvasBody.band)
    }

    private func show(_ section: CanvasSection) {
        deps.show(section, of: session)
        place.show(session, section)
    }

    private func addFile() {
        if deps.addFile(to: session) {
            place.show(session, .files)
        }
    }

    /// Brings the session back beside its canvas, or hides the canvas where the stage is too narrow for both.
    private func uncover() {
        if let widen {
            widen(false)
        } else {
            hide()
        }
    }

    /// The question stands in a box now, so that box comes into view with the keyboard.
    private func asked() {
        if session.isDosi {
            deps.workbench.askDosi()
        } else {
            uncover()
            deps.stage.select(session.id)
        }
    }

    private func save(_ name: String, _ data: Data) throws {
        let panel = NSSavePanel()
        panel.nameFieldStringValue = name
        guard panel.runModal() == .OK, let url = panel.url else { return }
        try data.write(to: url, options: .atomic)
    }
}

private struct DosiCanvasHideButton: View {
    let hover: TileHover
    let hide: () -> Void

    var body: some View {
        IconButton(title: "Hide canvas", symbol: .canvas, identifier: "canvas.hide", size: 26, action: hide)
            .resting(!hover.inside)
    }
}
