import KodosiBridge
import SwiftUI
import UniformTypeIdentifiers
#if os(macOS)
    import AppKit
#else
    import PhotosUI
#endif

extension SessionChat {
    var unsent: Bool {
        typed || ((quote != nil || !attachments.isEmpty) && answering == nil)
    }

    var sendable: Bool {
        unsent && canWrite && canCompose && !sending && (answering != nil || attachments.preparing == 0)
    }
}

extension DraftAttachments {
    func attach(_ items: [NSItemProvider]) -> Bool {
        var took = false
        for item in items {
            #if os(macOS)
                if item.hasItemConformingToTypeIdentifier(UTType.fileURL.identifier) {
                    attach(file: { try await item.file() }, copied: false)
                    took = true
                    continue
                }
            #else
                if item.pictureType == nil, item.fileType != nil {
                    attach(file: { try await FileCopy.make(of: item) }, copied: true)
                    took = true
                    continue
                }
            #endif
            if item.pictureType != nil {
                attach { try await FileCopy.picture(of: item) }
                took = true
            }
        }
        return took
    }
}

#if os(macOS)
    private extension NSItemProvider {
        func file() async throws -> URL {
            try await withCheckedThrowingContinuation { answer in
                _ = loadObject(ofClass: URL.self) { url, error in
                    answer.resume(with: Result {
                        guard let url, url.isFileURL else { throw error ?? CocoaError(.fileReadUnknown) }
                        return url
                    })
                }
            }
        }
    }
#endif

struct MessageFiles: View {
    @Environment(\.theme) private var theme
    let files: [String]
    var size: CGFloat = 26

    var body: some View {
        FlowLayout(spacing: 4) {
            ForEach(Array(files.enumerated()), id: \.offset) { _, name in
                HStack(spacing: 5) {
                    FileIcon(name: name, kind: .page, size: (size * 0.62).rounded())
                    Text(verbatim: name).appTextStyle(.caption).foregroundStyle(theme.colors.inkMuted)
                        .lineLimit(1).truncationMode(.middle)
                }
                .padding(.leading, 5).padding(.trailing, 8)
                .frame(height: size).frame(maxWidth: 200)
                .well(Radius.xs)
                .accessibilityElement(children: .combine)
            }
        }
    }
}

public struct ChatDraftFiles: View {
    @Environment(\.theme) private var theme
    let attachments: DraftAttachments
    let identifier: String

    public init(_ attachments: DraftAttachments, identifier: String) {
        self.attachments = attachments
        self.identifier = identifier
    }

    public var body: some View {
        SteadyScrollView(.horizontal) {
            HStack(spacing: 10) {
                ForEach(Array(attachments.pictures.enumerated()), id: \.element.id) { index, picture in
                    ChatDraftPictureView(picture: picture)
                        .accessibilityIdentifier("\(identifier).draft.picture.\(index)")
                        .overlay(alignment: .topTrailing) {
                            removeKey("\(identifier).draft.picture.remove.\(index)") { attachments.remove(picture) }
                                .disabled(attachments.inFlight.contains(picture.id))
                        }
                }
                ForEach(Array(attachments.files.enumerated()), id: \.element.id) { index, file in
                    ChatDraftFileView(file: file)
                        .accessibilityIdentifier("\(identifier).draft.file.\(index)")
                        .overlay(alignment: .topTrailing) {
                            removeKey("\(identifier).draft.file.remove.\(index)") { attachments.remove(file) }
                                .disabled(attachments.inFlight.contains(file.id))
                        }
                }
                ForEach(0 ..< attachments.preparing, id: \.self) { index in
                    ChatDraftPictureView(picture: nil)
                        .accessibilityIdentifier("\(identifier).draft.preparing.\(index)")
                }
            }
            .padding(.top, 10).padding(.horizontal, 10).padding(.trailing, 6)
            .animation(theme.motion.snappy, value: attachments.pictures.map(\.id))
            .animation(theme.motion.snappy, value: attachments.files.map(\.id))
            .animation(theme.motion.snappy, value: attachments.preparing)
        }
        .scrollIndicators(.hidden)
    }

    private func removeKey(_ identifier: String, action: @escaping () -> Void) -> some View {
        IconButton(title: "Remove", bundle: .module, symbol: .close, identifier: identifier, size: 20, action: action)
            .raisedCapsule(fill: theme.colors.lifted, elevation: .lifted)
            .offset(x: 7, y: -7)
    }
}

private struct ChatDraftPictureView: View {
    @Environment(\.theme) private var theme
    let picture: ChatDraftPicture?

    var body: some View {
        let shape = RoundedRectangle(cornerRadius: Radius.sm, style: .continuous)
        Group {
            if let thumbnail = picture?.thumbnail {
                Image(decorative: thumbnail, scale: 3).resizable().scaledToFill()
            } else if picture == nil {
                Spinner(size: 14)
            } else {
                Image(icon: .picture).foregroundStyle(theme.colors.inkFaint)
            }
        }
        // A picture that is longer than its place shows its upper part.
        .frame(width: 48, height: 48, alignment: picture?.thumbnail == nil ? .center : .top)
        .clipShape(shape)
        .overlay { shape.strokeBorder(theme.colors.hairline, lineWidth: 0.5) }
        .accessibilityElement()
        .accessibilityLabel(picture == nil ? Text("Getting ready", bundle: .module) : Text("Picture", bundle: .module))
    }
}

private struct ChatDraftFileView: View {
    @Environment(\.theme) private var theme
    let file: ChatDraftFile

    var body: some View {
        HStack(spacing: 7) {
            FileIcon(name: file.name, kind: .page, size: 26)
            Text(verbatim: file.name).appTextStyle(.caption).foregroundStyle(theme.colors.ink)
                .lineLimit(2).truncationMode(.middle)
        }
        .padding(.leading, 8).padding(.trailing, 12)
        .frame(height: 48).frame(maxWidth: 160, alignment: .leading)
        .well(Radius.sm)
        .accessibilityElement(children: .combine)
    }
}

public struct ChatAttachKey: View {
    @Environment(\.theme) private var theme
    let attachments: DraftAttachments
    let enabled: Bool
    let identifier: String
    @State private var pickingFiles = false
    #if os(iOS)
        @State private var pickingPhotos = false
        @State private var picked: [PhotosPickerItem] = []
    #endif

    public init(_ attachments: DraftAttachments, enabled: Bool, identifier: String) {
        self.attachments = attachments
        self.enabled = enabled
        self.identifier = identifier
    }

    public var body: some View {
        key.disabled(!enabled || attachments.room == 0)
            .fileImporter(isPresented: $pickingFiles, allowedContentTypes: [.item], allowsMultipleSelection: true) { result in
                for file in (try? result.get()) ?? [] {
                    attachments.attach(file: { try await FileCopy.make(of: file) }, copied: true)
                }
            }
    }

    private var key: some View {
        #if os(iOS)
            Menu {
                Button { pickingPhotos = true } label: {
                    Label { Text("Photos", bundle: .module) } icon: { Image(icon: .picture) }
                }
                Button { pickingFiles = true } label: {
                    Label { Text("Files", bundle: .module) } icon: { Image(icon: .folder) }
                }
            } label: {
                Image(icon: .add).font(.system(size: 14, weight: .medium))
                    .foregroundStyle(enabled && attachments.room > 0 ? theme.colors.inkMuted : theme.colors.inkFaint)
                    .frame(width: 30, height: 30)
                    .contentShape(RoundedRectangle(cornerRadius: Radius.sm, style: .continuous))
                    .touchTarget()
            }
            .menuStyle(.button)
            .buttonStyle(PressScaleStyle())
            .accessibilityLabel(Text("Attach", bundle: .module))
            .accessibilityIdentifier(identifier)
            .photosPicker(isPresented: $pickingPhotos, selection: $picked, maxSelectionCount: max(1, attachments.room), matching: .images,
                          preferredItemEncoding: .current)
            .onChange(of: picked) { _, items in
                guard !items.isEmpty else { return }
                picked = []
                for item in items {
                    attachments.attach { try await item.loadTransferable(type: FileCopy.Photo.self)?.data }
                }
            }
        #else
            IconButton(title: "Attach", bundle: .module, symbol: .add, identifier: identifier, size: 30) { pickingFiles = true }
        #endif
    }
}

public extension View {
    /// Files that a person drops here go to a message.
    func takesFiles(_ attachments: DraftAttachments, enabled: Bool) -> some View {
        takesFiles(attachments, words: nil, enabled: enabled)
    }
}

extension View {
    /// The words that a person drops here go to the draft. One place takes both: of two that lie one in the other, macOS asks
    /// only the inner one.
    func takesFiles(_ attachments: DraftAttachments, words: MessageDraft?, enabled: Bool) -> some View {
        modifier(ChatFileDropping(attachments: attachments, words: words, enabled: enabled))
        #if os(macOS)
            .environment(\.composerAttachments, enabled ? attachments : nil)
        #endif
    }
}

private struct ChatFileDropping: ViewModifier {
    let attachments: DraftAttachments
    let words: MessageDraft?
    let enabled: Bool
    @State private var targeted = false

    func body(content: Content) -> some View {
        content
            .overlay { DropSlot(radius: Radius.lg, shown: targeted).padding(6) }
            .onDrop(
                of: MessageDrop.files + (words == nil ? [] : MessageDrop.words),
                delegate: MessageDrop(attachments: attachments, draft: words, enabled: enabled, targeted: $targeted),
            )
    }
}

private struct MessageDrop: DropDelegate {
    #if os(macOS)
        static let files: [UTType] = [.fileURL, .image]
    #else
        static let files: [UTType] = [.data]
    #endif
    static let words: [UTType] = [.plainText]

    let attachments: DraftAttachments
    let draft: MessageDraft?
    let enabled: Bool
    @Binding var targeted: Bool

    func validateDrop(info _: DropInfo) -> Bool {
        enabled
    }

    func dropEntered(info _: DropInfo) {
        targeted = true
    }

    func dropExited(info _: DropInfo) {
        targeted = false
    }

    /// Files first: asked for words, a text file would give what is written in it.
    func performDrop(info: DropInfo) -> Bool {
        targeted = false
        return attachments.attach(info.itemProviders(for: Self.files)) || write(info.itemProviders(for: Self.words))
    }

    private func write(_ items: [NSItemProvider]) -> Bool {
        guard let draft, items.count == 1, items[0].canLoadObject(ofClass: String.self) else { return false }
        _ = items[0].loadObject(ofClass: String.self) { text, _ in
            guard let text else { return }
            Task { @MainActor in draft.write(text) }
        }
        return true
    }
}

#if os(macOS)
    extension EnvironmentValues {
        @Entry var composerAttachments: DraftAttachments?
    }

    extension DraftAttachments {
        static let pictureTypes: [NSPasteboard.PasteboardType] = [
            .png, .init(UTType.jpeg.identifier), .init(UTType.gif.identifier),
            .init(UTType.webP.identifier), .init(UTType.heic.identifier), .tiff,
        ]

        func attach(from board: NSPasteboard) -> Bool {
            let files = board.readObjects(forClasses: [NSURL.self], options: [.urlReadingFileURLsOnly: true]) as? [URL] ?? []
            for file in files {
                attach(file: { file }, copied: false)
            }
            if !files.isEmpty {
                return true
            }
            guard board.availableType(from: [.string]) == nil else { return false }
            var took = false
            for item in board.pasteboardItems ?? [] {
                guard let type = item.availableType(from: Self.pictureTypes) else { continue }
                attach { item.data(forType: type) }
                took = true
            }
            return took
        }
    }
#endif
