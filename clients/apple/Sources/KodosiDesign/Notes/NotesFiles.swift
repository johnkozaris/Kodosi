#if os(macOS)
    import AppKit
    import UniformTypeIdentifiers

    /// Reads what a person picks or pastes for a note, as the page takes it.
    enum NotesFiles {
        private struct File: Encodable {
            let name: String
            let mime: String
            let size: Int
            let data: String?
            let localPath: String?
        }

        private struct Document: Encodable {
            let name: String
            let text: String
        }

        private static let mostFiles = 20
        private static let mostPictureBytes = 25 * 1024 * 1024
        private static let none = "null"

        @MainActor
        static func pick(markdown: Bool) async throws -> String {
            let panel = NSOpenPanel()
            panel.allowsMultipleSelection = true
            panel.canChooseDirectories = false
            if markdown {
                panel.allowedContentTypes = ["md", "markdown"].compactMap { UTType(filenameExtension: $0) } + [.plainText]
            }
            guard await panel.begin() == .OK else { return "[]" }
            let urls = Array(panel.urls.prefix(mostFiles))
            return try await markdown ? documents(urls) : files(urls)
        }

        /// The picture in the clipboard, or a file with one.
        @MainActor
        static func pasted() async throws -> String {
            let board = NSPasteboard.general
            let urls = board.readObjects(forClasses: [NSURL.self], options: [.urlReadingFileURLsOnly: true]) as? [URL] ?? []
            let change = board.changeCount
            if let file = try await picture(in: Array(urls.prefix(mostFiles))) {
                return file
            }
            guard change == board.changeCount else { return none }
            if let png = board.data(forType: .png) {
                return try await picture(png)
            }
            guard let tiff = NSImage(pasteboard: board)?.tiffRepresentation else { return none }
            return try await picture(tiff, convert: true)
        }

        @concurrent
        private static func documents(_ urls: [URL]) async throws -> String {
            var budget = 2 * 1024 * 1024
            var documents: [Document] = []
            for url in urls {
                let most = min(budget, 256 * 1024)
                guard most > 0 else { break }
                guard let data = read(url, most: most), let text = String(data: data, encoding: .utf8) else { continue }
                budget -= data.count
                documents.append(Document(name: url.lastPathComponent, text: text))
            }
            return try encoded(documents)
        }

        /// A file that is too large goes without its bytes. The page names it then.
        @concurrent
        private static func files(_ urls: [URL]) async throws -> String {
            var budget = 30 * 1024 * 1024
            let files = urls.map { url in
                let values = try? url.resourceValues(forKeys: [.fileSizeKey, .contentTypeKey])
                let type = values?.contentType ?? UTType(filenameExtension: url.pathExtension)
                let mime = type?.preferredMIMEType ?? "application/octet-stream"
                let isImage = type?.conforms(to: .image) == true || mime.hasPrefix("image/")
                let data = read(url, most: min(budget, isImage ? mostPictureBytes : 22 * 1024))
                budget -= data?.count ?? 0
                return File(
                    name: url.lastPathComponent, mime: mime, size: data?.count ?? values?.fileSize ?? 0,
                    data: data?.base64EncodedString(), localPath: url.path(percentEncoded: false),
                )
            }
            return try encoded(files)
        }

        @concurrent
        private static func picture(in urls: [URL]) async throws -> String? {
            for url in urls {
                let type = (try? url.resourceValues(forKeys: [.contentTypeKey]).contentType) ?? UTType(filenameExtension: url.pathExtension)
                guard let type, type.conforms(to: .image), let data = read(url, most: mostPictureBytes) else { continue }
                return try encoded(File(
                    name: url.lastPathComponent, mime: type.preferredMIMEType ?? "image/png",
                    size: data.count, data: data.base64EncodedString(), localPath: url.path(percentEncoded: false),
                ))
            }
            return nil
        }

        @concurrent
        private static func picture(_ data: Data, convert: Bool = false) async throws -> String {
            let png = convert ? NSBitmapImageRep(data: data)?.representation(using: .png, properties: [:]) : data
            guard let png, png.count <= mostPictureBytes else { return none }
            return try encoded(File(name: "image.png", mime: "image/png", size: png.count, data: png.base64EncodedString(), localPath: nil))
        }

        private nonisolated static func read(_ url: URL, most: Int) -> Data? {
            guard most > 0, let handle = try? FileHandle(forReadingFrom: url) else { return nil }
            defer { try? handle.close() }
            guard let data = try? handle.read(upToCount: most + 1), data.count <= most else { return nil }
            return data
        }

        private nonisolated static func encoded(_ value: some Encodable) throws -> String {
            try String(decoding: JSONEncoder().encode(value), as: UTF8.self)
        }
    }
#endif
