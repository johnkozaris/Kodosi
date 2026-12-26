import Foundation
import KodosiBridge
import KodosiDesign
import KodosiLinks
import SwiftUI
#if os(macOS)
    import AppKit
#endif

public extension AppCore {
    /// A session, or Dosi's canvas on one of the computers, which is in no list.
    func canvasSession(_ id: String) -> RuntimeSession? {
        sessions.session(id) ?? dosi.canvases.first { $0.id == id }
    }

    func openBrowser(of session: RuntimeSession) {
        commands.attempt { [canvas] in try await canvas.openBrowser(of: session) }
    }

    func openScreen(of session: RuntimeSession) {
        commands.attempt { [canvas] in try await canvas.openScreen(of: session) }
    }

    /// Shows a part of the canvas. A browser or a screen that is not there yet opens.
    func show(_ section: CanvasSection, of session: RuntimeSession) {
        let held = session.canvas?.sections.contains(section) == true
        switch section {
        case .browser where !held: openBrowser(of: session)
        case .screen where !held: openScreen(of: session)
        default: canvas.show(section, in: session)
        }
    }

    /// The links in the chat, in the terminal and on the canvas of a session. `open` shows the canvas once a file of a link is on it.
    func links(of session: RuntimeSession, open: @escaping () -> Void = {}) -> SessionLinks {
        SessionLinks(otherComputer: session.otherComputer) { [commands, canvas] link in
            commands.attempt {
                try await canvas.show(file: link, in: session.id)
                open()
            }
        }
    }
}

/// What a session's canvas holds, under the header that each app gives it: the bar of its files, and what is open.
public struct CanvasContent: View {
    @Environment(AppCore.self) private var app
    @State private var frames = CanvasFrames()
    @State private var markup: Markup?
    @Binding private var marking: Bool
    private let session: RuntimeSession
    private let typing: Bool
    private let add: () -> Void
    private let show: (CanvasSection) -> Void
    private let save: (String, Data) throws -> Void
    private let asked: () -> Void
    private let close: () -> Void

    private struct Markup {
        /// It goes back to the run of the session that it was taken from.
        let session: RuntimeSession
        let shown: CanvasShown
        let picture: CGImage
        var sending = false
    }

    /// `asked` runs when the session or Dosi has a question about the canvas, and `close` when a computer's window is done.
    public init(
        session: RuntimeSession, marking: Binding<Bool>, typing: Bool = false, add: @escaping () -> Void, show: @escaping (CanvasSection) -> Void,
        save: @escaping (String, Data) throws -> Void, asked: @escaping () -> Void, close: @escaping () -> Void,
    ) {
        self.session = session
        _marking = marking
        self.typing = typing
        self.add = add
        self.show = show
        self.save = save
        self.asked = asked
        self.close = close
    }

    private var store: CanvasStore {
        app.canvas
    }

    public var body: some View {
        let current = store.current(session)
        let shelf = current?.section == .files && store.showsShelf(session.id)
        VStack(spacing: 0) {
            if current?.section == .files {
                CanvasFilesBar(session: session, store: store, chosen: current?.key, add: session.canControl ? add : nil, pick: pick,
                               remove: remove, actions: menu)
                Hairline()
            }
            ZStack {
                if store.watchingWindow(session), !app.locked {
                    let control = store.desktop(session)
                    DesktopWatch(DesktopTools(session, store: store), close: close)
                        .onDisappear { control.hide() }
                        .id(session.id)
                } else if store.showsEmptyFiles(session.id) {
                    CanvasFilesEmpty(add: session.canControl ? add : nil)
                } else if shelf {
                    CanvasShelf(session: session, store: store, pick: pick, remove: remove, actions: menu)
                } else if let current {
                    CanvasItemView(session: session, shown: current, store: store, frames: frames, pages: app.documentPages,
                                   links: app.links(of: session), typing: typing, ask: ask(current))
                        .id(current.key)
                } else if store.isOpening(session.id) {
                    Spinner(size: 20)
                } else if session.isDosi {
                    DosiCanvasEmpty(canvas: session)
                } else {
                    empty
                }
            }
            .transaction(value: current?.key) { $0.animation = nil }
            .transaction(value: shelf) { $0.animation = nil }
            .frame(maxWidth: .infinity, maxHeight: .infinity)
            .overlay(alignment: .top) {
                if let part = current.flatMap({ store.files.progress(of: $0.key, in: session.id) }) {
                    ReadingBar(part: part)
                }
            }
        }
        .allowsHitTesting(!marking)
        .accessibilityHidden(markup != nil)
        .overlay {
            if let markup {
                CanvasMarkupView(picture: markup.picture, title: markup.shown.title, sending: markup.sending, cancel: { marking = false },
                                 send: { send($0, note: $1, from: markup) })
            } else if marking {
                Spinner(size: 20)
            }
        }
        .task(id: marking) {
            markup = nil
            if marking { await beginMarkup() }
        }
        .onChange(of: current, initial: true) { _, current in
            if let current { store.saw(current, in: session.id) }
        }
    }

    private var empty: some View {
        SessionCanvasEmpty {
            if session.canControl {
                FlowLayout(spacing: 8) {
                    Button(action: add) { Label("Add a file…", icon: CanvasSymbol.addFile) }
                    Button { show(.browser) } label: { Label("Open Browser", icon: .browserA) }
                    if session.showsScreen == true {
                        Button { show(.screen) } label: { Label("Open Screen", icon: CanvasSymbol.screen) }
                    }
                }
                .buttonStyle(.kodosi(.secondary, size: .small))
            }
        }
    }

    @ContentBuilder private func menu(_ item: CanvasItem) -> some View {
        #if os(macOS)
            let gone: ButtonRole? = nil
        #else
            let gone: ButtonRole? = .destructive
        #endif
        if !item.missing {
            Button("Save a Copy…", icon: .save) {
                app.commands.attempt { try await save(item.name, store.files.source(of: item, in: session.id)) }
            }
            #if os(macOS)
                if session.kind == .local {
                    Button("Show in Finder", icon: .folder) {
                        NSWorkspace.shared.activateFileViewerSelecting([URL(filePath: item.filePath)])
                    }
                }
            #endif
        }
        if session.canAsk {
            Button(session.askTitle, icon: .messageAgent) { ask(about: .item(item), words: nil) }
            if store.current(session) == .item(item), store.takesMarks(session) {
                Button("Markup", icon: .edit) { marking = true }
            }
        }
        Divider()
        Button("Remove from Canvas", icon: .close, role: gone) { remove(item) }
        if (session.canvas?.files.count ?? 0) > 1 {
            Button("Remove All from Canvas", icon: .close, role: gone) {
                app.commands.attempt { try await store.removeAll(in: session.id) }
            }
        }
        if !item.missing {
            Divider()
            Button("Move to Trash", icon: .trash, role: gone) {
                app.commands.attempt { try await store.trash(item, in: session.id) }
            }
        }
    }

    private func pick(_ key: String) {
        store.pick(key, in: session.id)
    }

    private func remove(_ item: CanvasItem) {
        app.commands.attempt { try await store.remove([item.key], in: session.id) }
    }

    private func ask(_ current: CanvasShown) -> CanvasAsk? {
        guard session.canAsk else { return nil }
        return CanvasAsk(title: session.askTitle, agent: session.asked) { ask(about: current, words: $0) }
    }

    /// Puts a question about the item, or the words chosen in it, into the box of the session or of Dosi.
    private func ask(about shown: CanvasShown, words: String?) {
        app.commands.attempt {
            var words = words
            if words == nil, case let .item(item) = shown {
                words = await frames.selectedWords(of: item.key)
                if words == nil { words = await app.documentPages.selectedWords(of: item.key, in: session.id) }
            }
            let question = shown.question(about: words, in: session.workingDir)
            if session.isDosi {
                app.dosi.ask(about: question)
            } else if session.chats {
                app.chats.chat(session.id).begin(question)
            } else {
                try await app.sessions.mutate("session.input", session: session, fields: ["text": .string(question)])
            }
            asked()
        }
    }

    private func beginMarkup() async {
        guard let shown = store.current(session) else { return marking = false }
        do {
            guard let picture = try await picture(of: shown) else { throw CanvasError.unreadable }
            if !Task.isCancelled { markup = Markup(session: session, shown: shown, picture: picture) }
        } catch {
            guard !Task.isCancelled else { return }
            marking = false
            app.commands.report(error)
        }
    }

    /// What the canvas shows now. A page looks as the person has it, and the browser takes its picture itself.
    private func picture(of shown: CanvasShown) async throws -> CGImage? {
        switch shown {
        case let .item(item) where item.isPage:
            if let page = await frames.picture(of: item.key) { return page }
            return await app.documentPages.picture(of: item.key, in: session.id)
        case let .item(item):
            return try await AgentPicture.image(of: store.files.content(of: item, in: session.id).data, side: AgentPicture.shownSide)
        case .browser:
            return try await AgentPicture.image(of: store.files.browser(in: session.id), side: AgentPicture.shownSide)
        case .screen:
            return nil
        }
    }

    /// Without a chat the words stand in the terminal then, and the person sends them there.
    private func send(_ picture: CGImage, note: String, from markup: Markup) {
        self.markup?.sending = true
        app.commands.attempt {
            defer { self.markup?.sending = false }
            guard let picture = await AgentPicture.ready(picture) else { throw CanvasError.unreadable }
            try await store.mark(markup.shown, picture: picture, note: note, in: markup.session)
            marking = false
            if !session.isDosi, !session.chats { asked() }
        }
    }
}

/// Lets a person draw on what the canvas shows.
public struct CanvasMarkupKey: View {
    @Environment(AppCore.self) private var app
    private let session: RuntimeSession
    @Binding private var marking: Bool
    private let size: CGFloat

    public init(session: RuntimeSession, marking: Binding<Bool>, size: CGFloat) {
        self.session = session
        _marking = marking
        self.size = size
    }

    public var body: some View {
        if app.canvas.takesMarks(session) {
            IconButton(title: "Markup", symbol: .edit, identifier: "canvas.markup", size: size) { marking = true }
                .disabled(marking)
        }
    }
}

/// How much of a file has come from its computer.
private struct ReadingBar: View {
    @Environment(\.theme) private var theme
    let part: Double

    var body: some View {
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
