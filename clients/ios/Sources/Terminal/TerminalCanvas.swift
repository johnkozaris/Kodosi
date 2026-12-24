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
/// under the canvas key it came from. A press opens the canvas on it and a swipe sends it away. A computer's window
/// opens the canvas by itself.
struct CanvasBanner: View {
    @Environment(AppModel.self) private var model
    @Environment(\.theme) private var theme
    @Environment(\.accessibilityVoiceOverEnabled) private var voiceOver
    let session: RuntimeSession?
    /// The person sees the page that the canvas belongs to.
    let seen: Bool
    @Binding var open: Bool
    @State private var arrival: CanvasShown?

    private var sight: CanvasSight? {
        guard seen, let session else { return nil }
        return CanvasSight(session: session.id, canvas: session.canvas, open: open)
    }

    var body: some View {
        ZStack {
            if let arrival, let session, session.canvas?.shown(arrival.key) != nil {
                banner(arrival, in: session)
            }
        }
        .animation(theme.motion.spring, value: arrival)
        .task(id: arrival) {
            guard arrival != nil, !voiceOver else { return }
            try? await Task.sleep(for: .seconds(6))
            if !Task.isCancelled { arrival = nil }
        }
        .onChange(of: sight, initial: true) { _, sight in
            if let sight, let arrived = model.news(in: sight).arrived { arrival = arrived }
        }
        .onChange(of: session.map(model.canvas.watchingWindow) ?? false) { _, watching in
            if watching { open = true }
        }
        .onChange(of: open) { _, open in
            if open { arrival = nil }
        }
    }

    private func dismiss(from session: RuntimeSession) {
        model.canvas.closeCanvas(session.id)
        arrival = nil
    }

    private func banner(_ shown: CanvasShown, in session: RuntimeSession) -> some View {
        Button {
            model.canvas.open(shown, in: session)
            open = true
        } label: {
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
        .simultaneousGesture(DragGesture(minimumDistance: 12).onEnded { _ in dismiss(from: session) })
        .accessibilityAction(named: Text("Close")) { dismiss(from: session) }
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
            model.commands.attempt {
                for file in files {
                    try await model.sessions.canvas.attach(file, in: session.id)
                }
                added()
            }
        }
    }
}

struct CanvasScreen: View {
    @Environment(AppModel.self) private var model
    @Environment(\.dismiss) private var dismiss
    @Environment(\.theme) private var theme
    let sessionId: String
    @State private var typing = false
    @State private var addingFile = false
    @State private var copy: CanvasCopy?

    private var store: CanvasStore {
        model.sessions.canvas
    }

    var body: some View {
        let session = model.canvasSession(sessionId)
        let current = session.flatMap(store.current)
        let shows = session.map(store.showsSomething) == true || store.isOpening(sessionId)
        NavigationStack {
            Group {
                if let session {
                    CanvasContent(session: session, typing: typing && !model.locked, add: { addingFile = true },
                                  show: { model.show($0, of: session) }, save: { copy = CanvasCopy(name: $0, data: $1) },
                                  asked: { dismiss() }, close: { dismiss() })
                } else {
                    Color.clear
                }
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
                            model.show($0, of: session)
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
}
