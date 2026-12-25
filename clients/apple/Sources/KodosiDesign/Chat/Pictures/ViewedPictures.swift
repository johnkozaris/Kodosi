import KodosiBridge
import SwiftUI
#if os(macOS)
    import AppKit
    import UniformTypeIdentifiers
#endif

/// The pictures that a viewer has: the one that it shows, whole, and small ones of it and of those beside it.
@MainActor @Observable
final class ViewedPictures {
    private let chat: SessionChat
    private var small: [String: CGImage] = [:]
    private var whole: (name: String, image: CGImage)?
    private(set) var lost: Set<String> = []
    #if os(iOS)
        private var file: (name: String, url: URL)?
    #else
        /// The picture that was copied a moment ago.
        var copied: String?
    #endif

    init(of chat: SessionChat) {
        self.chat = chat
    }

    func image(of entry: ViewerPicture) -> CGImage? {
        wholeImage(of: entry) ?? chat.keptPicture(entry.picture, small: false) ?? smallImage(of: entry)
    }

    private func wholeImage(of entry: ViewerPicture) -> CGImage? {
        whole.flatMap { $0.name == entry.id ? $0.image : nil }
    }

    private func smallImage(of entry: ViewerPicture) -> CGImage? {
        small[entry.id] ?? chat.keptPicture(entry.picture, small: true)
    }

    func load(_ pictures: [ViewerPicture], around name: String) async {
        guard let index = pictures.firstIndex(where: { $0.id == name }) else { return }
        let near = pictures[max(0, index - 1) ... min(pictures.count - 1, index + 1)]
        let kept = Set(near.map(\.id))
        small = small.filter { kept.contains($0.key) }
        let entry = pictures[index]
        await loadSmall(entry)
        if whole?.name != name {
            let image = await chat.picture(entry.picture, small: false)
            guard !Task.isCancelled else { return }
            if let image {
                whole = (name, image)
            } else {
                lost.insert(name)
            }
        }
        #if os(iOS)
            if whole?.name == name, let url = try? await chat.pictureFile(entry.picture), !Task.isCancelled {
                file = (name, url)
            }
        #endif
        for entry in near where entry.id != name {
            await loadSmall(entry)
        }
    }

    private func loadSmall(_ entry: ViewerPicture) async {
        guard !Task.isCancelled, small[entry.id] == nil, let image = await chat.picture(entry.picture, small: true), !Task.isCancelled else { return }
        small[entry.id] = image
    }

    #if os(iOS)
        /// What goes to another app, once it is here.
        func shared(_ entry: ViewerPicture) -> (file: URL, preview: CGImage)? {
            guard let file, file.name == entry.id, let preview = smallImage(of: entry) ?? image(of: entry) else { return nil }
            return (file.url, preview)
        }
    #else
        func canCopy(_ entry: ViewerPicture) -> Bool {
            wholeImage(of: entry) != nil
        }

        func copy(_ entry: ViewerPicture) {
            guard let image = wholeImage(of: entry) else { return }
            Task {
                let isCopied = await CanvasPicture.copy(image) { try await FileCopy.data(of: chat.pictureFile(entry.picture)) }
                if isCopied { copied = entry.id }
            }
        }

        func save(_ entry: ViewerPicture) {
            let panel = NSSavePanel()
            panel.nameFieldStringValue = entry.id
            if let type = UTType(filenameExtension: (entry.id as NSString).pathExtension) {
                panel.allowedContentTypes = [type]
            }
            guard panel.runModal() == .OK, let target = panel.url else { return }
            Task {
                do {
                    try await Self.write(chat.pictureFile(entry.picture), to: target)
                } catch {
                    NSAlert(error: error).runModal()
                }
            }
        }

        @concurrent
        private static func write(_ file: URL, to target: URL) async throws {
            try await FileCopy.data(of: file).write(to: target, options: .atomic)
        }
    #endif
}
