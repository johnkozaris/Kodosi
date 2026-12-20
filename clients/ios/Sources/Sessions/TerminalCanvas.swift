import KodosiBridge
import KodosiDesign
import SwiftUI
import UniformTypeIdentifiers

struct CanvasKey: View {
    @Environment(\.theme) private var theme
    let session: RuntimeSession
    let canvas: CanvasStore
    let identifier: String
    let open: () -> Void

    var body: some View {
        let news = canvas.hasNews(session)
        Button(action: open) {
            Image(icon: .canvas)
                .font(.system(size: 12, weight: .semibold))
                .foregroundStyle(theme.colors.inkMuted)
                .hop(when: news)
                .frame(width: 36, height: 28)
                .overlay(alignment: .topTrailing) {
                    if news {
                        BreathingDot(color: theme.colors.glowOrange, size: 6).offset(x: -3, y: 3).transition(AnyTransition.pop)
                    }
                }
                .wellCapsule()
                .touchTarget()
        }
        .buttonStyle(PressScaleStyle())
        .accessibilityLabel(Text("Canvas"))
        .accessibilityValue(news ? Text("Something new") : Text(verbatim: ""))
        .accessibilityIdentifier(identifier)
    }
}

/// What just arrived on a canvas that is not in view, as itself: its sheet and its name on a lifted capsule,
/// under the canvas key it came from. A press opens the canvas on it and a swipe sends it away.
struct CanvasBanner: View {
    static let stay = Duration.seconds(6)

    @Environment(\.theme) private var theme
    let shown: CanvasShown
    let open: () -> Void
    let dismiss: () -> Void

    var body: some View {
        Button(action: open) {
            HStack(spacing: 8) {
                if case let .item(item) = shown {
                    FileIcon(name: item.name, kind: item.kind, size: 20, missing: item.missing)
                } else {
                    Image(icon: shown.symbol).font(scaled: 12, weight: .semibold).foregroundStyle(theme.colors.inkMuted)
                }
                Text(shown.title)
                    .appTextStyle(.footnote)
                    .foregroundStyle(theme.colors.ink)
                    .lineLimit(1)
                    .truncationMode(.middle)
            }
            .padding(.leading, 11).padding(.trailing, 14).controlHeight(34)
            .raisedCapsule(fill: theme.colors.lifted, elevation: .floating)
            .touchTarget(Capsule())
        }
        .buttonStyle(PressScaleStyle())
        .simultaneousGesture(DragGesture(minimumDistance: 12).onEnded { _ in dismiss() })
        .accessibilityAction(named: Text("Close"), dismiss)
        .accessibilityIdentifier("terminal.canvasBanner")
        .frame(maxWidth: .infinity, alignment: .trailing)
        .transition(.scale(scale: 0.6, anchor: .topTrailing).combined(with: .opacity))
    }
}

private struct CanvasCopy {
    let name: String
    let data: Data
}

struct CanvasFilePicker: ViewModifier {
    @Environment(AppModel.self) private var model
    @Binding var isPresented: Bool
    let session: RuntimeSession?
    let added: () -> Void

    func body(content: Content) -> some View {
        content.fileImporter(isPresented: $isPresented, allowedContentTypes: [.item], allowsMultipleSelection: true) { result in
            guard let session, case let .success(files) = result else { return }
            Task {
                do {
                    for file in files {
                        try await model.sessions.canvas.attach(file, in: session.id)
                    }
                    added()
                } catch { model.notices.show(error) }
            }
        }
    }
}

struct CanvasScreen: View {
    @Environment(AppModel.self) private var model
    @Environment(\.dismiss) private var dismiss
    @Environment(\.theme) private var theme
    let sessionId: String
    @State private var frames = CanvasFrames()
    @State private var typing = false
    @State private var addingFile = false
    @State private var copy: CanvasCopy?

    private var store: CanvasStore {
        model.sessions.canvas
    }

    var body: some View {
        let session = model.canvasSession(sessionId)
        let current = session.flatMap(store.current)
        let shelf = current?.section == .files && store.showsShelf(sessionId)
        let shows = session.map(store.showsSomething) == true || store.isOpening(sessionId)
        NavigationStack {
            VStack(spacing: 0) {
                if let session, current?.section == .files {
                    CanvasFilesBar(session: session, store: store, chosen: current?.key,
                                   add: session.canControl ? { addingFile = true } : nil)
                    { key in
                        store.pick(key, in: session.id)
                    } remove: { item in
                        remove([item.key], from: session)
                    } actions: { item in
                        actions(item, in: session)
                    }
                    Rectangle().fill(theme.colors.hairline.opacity(0.6)).frame(height: 0.5)
                }
                ZStack {
                    if let session, store.watchingWindow(session), !model.lock.locked {
                        DesktopWatch(DesktopTools(session, store: store)) { dismiss() }
                    } else if let session, shelf {
                        CanvasShelf(session: session, store: store) { key in
                            store.pick(key, in: session.id)
                        } remove: { item in
                            remove([item.key], from: session)
                        } actions: { item in
                            actions(item, in: session)
                        }
                    } else if let session, let current {
                        CanvasItemView(session: session, shown: current, store: store, frames: frames, pages: model.sessions.documentPages,
                                       typing: typing && !model.lock.locked, ask: ask(current, in: session))
                            .id(current.key)
                    } else if store.isOpening(sessionId) {
                        Spinner(size: 22)
                    } else if let session, session.isDosi {
                        DosiCanvasEmpty(canvas: session)
                    } else if session?.canvas == nil {
                        EmptyState(title: "The canvas shows nothing.") {
                            IconTile(symbol: .canvas, tint: TileTint.graphite, size: 52)
                        } actions: {
                            EmptyView()
                        }
                    }
                }
                .transaction(value: current?.key) { $0.animation = nil }
                .transaction(value: shelf) { $0.animation = nil }
                .frame(maxWidth: .infinity, maxHeight: .infinity)
            }
            .background(theme.colors.sheet)
            .navigationBarTitleDisplayMode(.inline)
            .toolbar {
                ToolbarItem(placement: .cancellationAction) {
                    IconButton(title: "Done", symbol: .close, identifier: "canvas.done", size: 32) {
                        store.closeCanvas(sessionId)
                        dismiss()
                    }
                }
                .sharedBackgroundVisibility(.hidden)
                if let session {
                    ToolbarItem(placement: .principal) {
                        CanvasSwitch(session: session, store: store, chosen: current?.section, named: true, identifier: "canvas.key") {
                            show($0, in: session)
                        }
                        .frame(minHeight: 44)
                    }
                    .sharedBackgroundVisibility(.hidden)
                }
                if let session, let current, session.canControl, current.section != .files {
                    ToolbarItem(placement: .primaryAction) {
                        IconButton(title: "Keyboard", symbol: typing ? .hideKeyboard : .keyboard,
                                   identifier: "canvas.keyboard", size: 32, active: typing) { typing.toggle() }
                            .disabled(current.section == .screen && !store.screenFeed(session.id).canControl)
                    }
                    .sharedBackgroundVisibility(.hidden)
                }
            }
        }
        .modifier(CanvasFilePicker(isPresented: $addingFile, session: session) {})
        .fileExporter(isPresented: Binding { copy != nil } set: { _ in copy = nil }, item: copy?.data, contentTypes: [.data],
                      defaultFilename: copy?.name) { _ in copy = nil }
        .onChange(of: current, initial: true) { _, current in
            if let current {
                store.saw(current, in: sessionId)
            }
        }
        .onChange(of: shows) { _, shows in
            if !shows {
                dismiss()
            }
        }
        .onChange(of: model.lock.locked) { _, locked in
            if locked, let session, store.watchingWindow(session) {
                store.closeCanvas(sessionId)
                dismiss()
            }
        }
    }

    @ContentBuilder
    private func actions(_ item: CanvasItem, in session: RuntimeSession) -> some View {
        if !item.missing {
            Button("Save a Copy…", icon: .save) { save(item, from: session) }
        }
        if session.asks {
            Button(session.askTitle, icon: .messageAgent) { ask(about: .item(item), words: nil, in: session) }
        }
        Divider()
        Button("Remove from Canvas", icon: .close, role: .destructive) { remove([item.key], from: session) }
        if (session.canvas?.files.count ?? 0) > 1 {
            Button("Remove All from Canvas", icon: .close, role: .destructive) {
                perform { try await store.removeAll(in: session.id) }
            }
        }
        if !item.missing {
            Divider()
            Button("Move to Trash", icon: .trash, role: .destructive) {
                perform { try await store.trash(item, in: session.id) }
            }
        }
    }

    private func ask(_ current: CanvasShown, in session: RuntimeSession) -> CanvasAsk? {
        guard session.asks else { return nil }
        return CanvasAsk(title: session.askTitle, agent: session.asked) { words in
            ask(about: current, words: words, in: session)
        }
    }

    private func ask(about shown: CanvasShown, words: String?, in session: RuntimeSession) {
        Task {
            let words: String? = if let words {
                words
            } else if case let .item(item) = shown {
                await selectedWords(of: item, in: session)
            } else {
                nil
            }
            let question = shown.question(about: words)
            if session.isDosi {
                model.dosi.ask(about: question)
                dismiss()
                return
            }
            do {
                if session.shownFace == .chat, session.face != nil {
                    model.sessions.chats.chat(session.id).write(question)
                } else {
                    try await model.sessions.mutate("session.input", session: session, fields: ["text": .string(question)])
                }
                dismiss()
            } catch { model.notices.show(error) }
        }
    }

    private func selectedWords(of item: CanvasItem, in session: RuntimeSession) async -> String? {
        if let words = await frames.selectedWords(of: item.key) {
            return words
        }
        return await model.sessions.documentPages.selectedWords(of: item.key, in: session.id)
    }

    private func save(_ item: CanvasItem, from session: RuntimeSession) {
        Task {
            do {
                let (_, data) = try await store.content(of: item, in: session.id)
                copy = CanvasCopy(name: item.name, data: data)
            } catch { model.notices.show(error) }
        }
    }

    /// Shows a kind of the canvas. One the canvas does not hold yet starts first: a file to pick, the shared
    /// browser, or the computer's screen.
    private func show(_ section: CanvasSection, in session: RuntimeSession) {
        let held = session.canvas?.sections.contains(section) == true
        switch section {
        case .files where !held: addingFile = true
        case .browser where !held: perform { try await store.openBrowser(of: session) }
        case .screen where !held: perform { try await store.openScreen(of: session) }
        default: store.show(section, in: session)
        }
    }

    private func remove(_ keys: [String], from session: RuntimeSession) {
        perform { try await store.remove(keys, in: session.id) }
    }

    private func perform(_ work: @escaping () async throws -> Void) {
        Task {
            do {
                try await work()
            } catch { model.notices.show(error) }
        }
    }
}
