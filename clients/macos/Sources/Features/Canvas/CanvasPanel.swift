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
    let widen: ((Bool) -> Void)?
    let hide: () -> Void
    @State private var frames = CanvasFrames()
    @State private var hover = TileHover()
    @State private var revealed = false

    var body: some View {
        let current = deps.canvas.current(session)
        let shelf = current?.section == .files && deps.canvas.showsShelf(session.id)
        let shown = revealed || theme.motion.reduced
        let add: (() -> Void)? = session.canControl ? { addFile() } : nil
        VStack(spacing: 0) {
            header(shown: shown)
            VStack(spacing: 0) {
                if current?.section == .files {
                    CanvasFilesBar(session: session, store: deps.canvas, chosen: current?.key, add: add) { key in
                        deps.canvas.pick(key, in: session.id)
                    } remove: { item in
                        remove([item.key])
                    } actions: { item in
                        actions(item)
                    }
                    Rectangle().fill(theme.colors.hairline.opacity(0.6)).frame(height: 0.5)
                }
                ZStack {
                    if deps.canvas.watchingWindow(session) {
                        let control = deps.canvas.desktop(session)
                        DesktopWatch(DesktopTools(session, store: deps.canvas), close: hide)
                            .onDisappear { control.hide() }
                            .id(session.id)
                    } else if deps.canvas.showsEmptyFiles(session.id) {
                        CanvasFilesEmpty(add: add)
                    } else if shelf {
                        CanvasShelf(session: session, store: deps.canvas) { key in
                            deps.canvas.pick(key, in: session.id)
                        } remove: { item in
                            remove([item.key])
                        } actions: { item in
                            actions(item)
                        }
                    } else if let current {
                        CanvasItemView(session: session, shown: current, store: deps.canvas, frames: frames, pages: deps.documentPages,
                                       ask: ask(current))
                            .id(current.key)
                    } else if deps.canvas.isOpening(session.id) {
                        Spinner(size: 18)
                    } else if session.isDosi {
                        DosiCanvasEmpty(canvas: session)
                    } else {
                        emptySessionCanvas
                    }
                }
                .transaction(value: current?.key) { $0.animation = nil }
                .transaction(value: shelf) { $0.animation = nil }
                .frame(maxWidth: .infinity, maxHeight: .infinity)
                .overlay(alignment: .top) { progress(current) }
                .dropDestination(for: URL.self) { urls, _ in
                    let files = urls.filter(\.isFileURL)
                    guard !files.isEmpty else { return false }
                    deps.add(files, to: session)
                    place.show(session, .files)
                    return true
                }
            }
            .background(CanvasContentGround())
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
        .onHover { inside in withAnimation(theme.motion.hover) { hover.inside = inside } }
        .onChange(of: current, initial: true) { _, current in
            if let current {
                deps.canvas.saw(current, in: session.id)
            }
        }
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
            if session.isDosi {
                DosiCanvasHideButton(hover: hover, hide: hide)
            } else {
                SessionTileTrailingControls(
                    session: session, isFocused: isFocused, projectEmbedded: projectEmbedded,
                    showsActions: true, isClosing: false, canvasWide: wide, widen: widen,
                    find: deps.workbench.showsChat(session) && !session.showsChatProgress ? {
                        if wide {
                            uncover()
                        }
                        deps.workbench.findRequest = .session(session.id)
                    } : nil,
                ) {
                    deps.workbench.closeRequest = session.id
                }
            }
        }
        .padding(.leading, wide ? 7 : 7 + CanvasBody.clearance).padding(.trailing, 6).frame(height: CanvasBody.band)
    }

    private var emptySessionCanvas: some View {
        SessionCanvasEmpty {
            if session.canControl {
                FlowLayout(spacing: 8) {
                    Button { addFile() } label: { Label("Add a file…", icon: CanvasSymbol.addFile) }
                    Button { show(.browser) } label: { Label("Open Browser", icon: .browserA) }
                    if session.showsScreen == true {
                        Button { show(.screen) } label: { Label("Open Screen", icon: CanvasSymbol.screen) }
                    }
                }
                .buttonStyle(.kodosi(.secondary, size: .small))
            }
        }
    }

    private func show(_ section: CanvasSection) {
        let held = session.canvas?.sections.contains(section) == true
        switch section {
        case .browser where !held: deps.openBrowser(of: session)
        case .screen where !held: deps.openScreen(of: session)
        default: break
        }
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

    @ContentBuilder
    private func actions(_ item: CanvasItem) -> some View {
        if !item.missing {
            Button("Save a Copy…", icon: .save) { save(item) }
            if session.kind == .local {
                Button("Show in Finder", icon: .folder) {
                    NSWorkspace.shared.activateFileViewerSelecting([URL(filePath: item.filePath)])
                }
            }
        }
        if session.asks {
            Button(session.askTitle, icon: .messageAgent) { ask(about: .item(item), words: nil) }
        }
        Divider()
        Button("Remove from Canvas", icon: .close) { remove([item.key]) }
        if (session.canvas?.files.count ?? 0) > 1 {
            Button("Remove All from Canvas", icon: .close) {
                perform { try await deps.canvas.removeAll(in: session.id) }
            }
        }
        if !item.missing {
            Divider()
            Button("Move to Trash", icon: .trash) {
                perform { try await deps.canvas.trash(item, in: session.id) }
            }
        }
    }

    @ContentBuilder
    private func progress(_ current: CanvasShown?) -> some View {
        if let current, let part = deps.canvas.read(current.key, in: session.id) {
            GeometryReader { geometry in
                Capsule().fill(theme.colors.accent)
                    .frame(width: max(6, geometry.size.width * part), height: 2)
                    .animation(theme.motion.snappy, value: part)
            }
            .frame(height: 2)
            .transition(.opacity)
            .accessibilityHidden(true)
        }
    }

    private func ask(_ current: CanvasShown?) -> CanvasAsk? {
        guard let current, session.asks else { return nil }
        return CanvasAsk(title: session.askTitle, agent: session.asked) { words in
            ask(about: current, words: words)
        }
    }

    private func ask(about shown: CanvasShown, words: String?) {
        Task {
            let words: String? = if let words {
                words
            } else if case let .item(item) = shown {
                await selectedWords(of: item)
            } else {
                nil
            }
            let question = shown.question(about: words)
            if session.isDosi {
                deps.askDosi(about: question)
                return
            }
            do {
                if deps.workbench.showsChat(session), session.face != nil {
                    deps.chats.chat(session.id).write(question)
                } else {
                    try await deps.sessions.mutate("session.input", session: session, fields: ["text": .string(question)])
                }
                uncover()
                deps.workbench.selectSession(session.id)
            } catch { deps.show(error) }
        }
    }

    private func selectedWords(of item: CanvasItem) async -> String? {
        if let words = await frames.selectedWords(of: item.key) {
            return words
        }
        return await deps.documentPages.selectedWords(of: item.key, in: session.id)
    }

    private func remove(_ keys: [String]) {
        perform { try await deps.canvas.remove(keys, in: session.id) }
    }

    private func perform(_ work: @escaping () async throws -> Void) {
        Task {
            do {
                try await work()
            } catch { deps.show(error) }
        }
    }

    private func save(_ item: CanvasItem) {
        Task {
            do {
                let data = try await deps.canvas.source(of: item, in: session.id)
                let panel = NSSavePanel()
                panel.nameFieldStringValue = item.name
                guard panel.runModal() == .OK, let url = panel.url else { return }
                try data.write(to: url, options: .atomic)
            } catch { deps.show(error) }
        }
    }
}

private struct CanvasContentGround: View {
    @Environment(\.theme) private var theme

    var body: some View {
        theme.colors.sheet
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
