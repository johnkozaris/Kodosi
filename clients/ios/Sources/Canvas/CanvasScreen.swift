import KodosiBridge
import KodosiDesign
import SwiftUI
import UniformTypeIdentifiers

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
    @Environment(\.verticalSizeClass) private var height
    @AppStorage(DocumentViewers.storageKey) private var viewers = DocumentViewers()
    let sessionId: String
    @State private var typing = false
    @State private var keyboard = false
    @State private var addingFile = false
    @State private var copy: CanvasCopy?

    private var store: CanvasStore {
        model.sessions.canvas
    }

    var body: some View {
        let session = model.canvasSession(sessionId)
        let current = session.flatMap(store.current)
        let shows = session.map(store.showsSomething) == true || store.isOpening(sessionId)
        let marks = model.marksPages.isOpen(on: sessionId)
        let low = keyboard && height == .compact
        // The keyboard of a browser and of a screen goes with the key in the header.
        let header = !low || !(marks || current?.section == .files)
        NavigationStack {
            Group {
                if let session {
                    CanvasContent(session: session, typing: typing && !marks && !model.locked, add: { addingFile = true },
                                  show: { model.show($0, of: session) }, save: { copy = CanvasCopy(name: $0, data: $1) },
                                  asked: { dismiss() }, close: { dismiss() })
                } else {
                    Color.clear
                }
            }
            .background(theme.colors.sheet)
            // Only the keyboard takes that much from the lower edge.
            .onGeometryChange(for: Bool.self) { $0.safeAreaInsets.bottom > 100 } action: { keyboard = $0 }
            .environment(\.lowCanvas, low)
            .toolbar(header ? .visible : .hidden, for: .navigationBar)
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
                if let session, marks || store.takesMarks(session, viewers: viewers) {
                    ToolbarItem(placement: .primaryAction) { CanvasMarksKey(session: session, store: store, pages: model.marksPages) }
                        .sharedBackgroundVisibility(.hidden)
                }
                if let session, let current, session.canControl, current.section != .files {
                    ToolbarItem(placement: .primaryAction) {
                        IconButton(title: "Keyboard", symbol: typing ? .hideKeyboard : .keyboard,
                                   identifier: "canvas.keyboard", size: 32, active: typing) { typing.toggle() }
                            .disabled(marks || current.section == .screen && !store.screenFeed(session.id).canControl)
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
