#if os(macOS)
    import AppKit
#else
    import UIKit
#endif
import KodosiBridge
import UniformTypeIdentifiers
import WebKit

struct NotesSharePayload: Decodable {
    let text: String
    let immediate: Bool?
    let ink: String?

    var draftInk: Data? {
        guard immediate == false, let ink, ink.utf8.count <= 4 * 1024 * 1024, ink.hasPrefix("iVBORw0KGgo") else { return nil }
        return Data(base64Encoded: ink)
    }
}

struct NotesFilePayload: Decodable {
    let name: String
    let data: String
}

private struct NotesSendEnvelope: Decodable {
    let targetId: String
    let payload: NotesSharePayload
}

private struct NotesPickedFile: Encodable, Sendable {
    let name: String
    let mime: String
    let size: Int
    let data: String?
    let localPath: String?
}

private struct NotesImportedDoc: Encodable, Sendable {
    let name: String
    let text: String
}

@MainActor
final class NotesMessages: NSObject, WKScriptMessageHandler, WKScriptMessageHandlerWithReply {
    static let names = ["notes", "finished", "ready", "close", "copy", "newSession", "share", "saveFile", "openUrl"]
    static let requests = ["send", "pickFile", "readClipboardImage", "importMarkdown", "showFile"]

    var frame: (String) -> Void = { _ in }
    var stopped = false
    var finished: (() -> Void)?
    var ready: () -> Void = {}
    var close: () -> Void = {}
    var actions: NotesActions
    var onSaveFile: (NotesFilePayload) -> Void = { _ in }

    init(actions: NotesActions) {
        self.actions = actions
    }

    func userContentController(_: WKUserContentController, didReceive message: WKScriptMessage) {
        guard !stopped, message.frameInfo.isMainFrame else { return }
        let text = message.body as? String
        switch message.name {
        case "finished":
            finished?()
        case "notes":
            if let text {
                frame(text)
            }
        case _ where finished != nil:
            break
        case "ready":
            ready()
        case "close":
            close()
        case "newSession":
            actions.newSession?()
        case "copy":
            if let text {
                copy(text)
            }
        case "share":
            if let text, let payload = try? JSONDecoder().decode(NotesSharePayload.self, from: Data(text.utf8)) {
                actions.share(payload.text)
            }
        case "saveFile":
            if let text, let payload = try? JSONDecoder().decode(NotesFilePayload.self, from: Data(text.utf8)) {
                onSaveFile(payload)
            }
        case "openUrl":
            if let text, let url = URL(string: text), ["http", "https"].contains(url.scheme?.lowercased() ?? "") {
                actions.openUrl(url)
            }
        default:
            break
        }
    }

    func userContentController(
        _: WKUserContentController,
        didReceive message: WKScriptMessage,
        replyHandler: @escaping @MainActor @Sendable (Any?, String?) -> Void,
    ) {
        Task { @MainActor in
            let result = try? await reply(to: message)
            replyHandler(result ?? NSNull(), nil)
        }
    }

    private func reply(to message: WKScriptMessage) async throws -> Any? {
        guard !stopped, finished == nil, message.frameInfo.isMainFrame else { return nil }
        switch message.name {
        case "send":
            guard let text = message.body as? String,
                  let envelope = try? JSONDecoder().decode(NotesSendEnvelope.self, from: Data(text.utf8))
            else { return false }
            let words = envelope.payload.text.trimmingCharacters(in: .whitespacesAndNewlines)
            guard !words.isEmpty, let immediate = envelope.payload.immediate else { return false }
            var picture: ChatDraftPicture?
            if envelope.payload.ink != nil {
                guard let data = envelope.payload.draftInk, let ready = await ChatDraftPicture.ready(data),
                      !stopped, finished == nil else { return false }
                picture = ready
            }
            return await actions.send(envelope.targetId, words, immediate, picture)
        #if os(macOS)
            case "pickFile", "importMarkdown":
                let markdown = message.name == "importMarkdown"
                let panel = NSOpenPanel()
                panel.allowsMultipleSelection = true
                panel.canChooseDirectories = false
                if markdown {
                    panel.allowedContentTypes = ["md", "markdown"].compactMap { UTType(filenameExtension: $0) } + [.plainText]
                }
                guard await panel.begin() == .OK, !stopped else { return "[]" }
                return try await Self.selection(Array(panel.urls.prefix(20)), markdown: markdown)
            case "readClipboardImage":
                let board = NSPasteboard.general
                let urls = board.readObjects(forClasses: [NSURL.self], options: [.urlReadingFileURLsOnly: true]) as? [URL] ?? []
                let change = board.changeCount
                if let file = try await Self.clipboardFile(Array(urls.prefix(20))) {
                    return file
                }
                guard !stopped, change == board.changeCount else { return "null" }
                if let png = board.data(forType: .png) {
                    return try await Self.clipboardPNG(png)
                }
                guard let image = NSImage(pasteboard: board),
                      let tiff = image.tiffRepresentation
                else { return "null" }
                return try await Self.clipboardPNG(tiff, convert: true)
            case "showFile":
                guard let path = message.body as? String, FileManager.default.fileExists(atPath: path) else { return false }
                NSWorkspace.shared.activateFileViewerSelecting([URL(filePath: path)])
                return true
        #endif
        default:
            return nil
        }
    }

    private func copy(_ text: String) {
        #if os(macOS)
            NSPasteboard.general.clearContents()
            NSPasteboard.general.setString(text, forType: .string)
        #else
            UIPasteboard.general.string = text
        #endif
    }
}

#if os(macOS)
    private extension NotesMessages {
        nonisolated static func readBounded(_ url: URL, maxBytes: Int) -> Data? {
            guard maxBytes > 0, let handle = try? FileHandle(forReadingFrom: url) else { return nil }
            defer { try? handle.close() }
            guard let data = try? handle.read(upToCount: maxBytes + 1), data.count <= maxBytes else { return nil }
            return data
        }

        @concurrent
        static func selection(_ urls: [URL], markdown: Bool) async throws -> String {
            if markdown {
                var budget = 2 * 1024 * 1024
                var docs: [NotesImportedDoc] = []
                for url in urls {
                    let maxRead = min(budget, 256 * 1024)
                    guard maxRead > 0 else { break }
                    if let reported = try? url.resourceValues(forKeys: [.fileSizeKey]).fileSize, reported > maxRead {
                        continue
                    }
                    guard let data = Self.readBounded(url, maxBytes: maxRead),
                          let text = String(data: data, encoding: .utf8)
                    else { continue }
                    budget -= data.count
                    docs.append(NotesImportedDoc(name: url.lastPathComponent, text: text))
                }
                return try encoded(docs)
            }
            var budget = 30 * 1024 * 1024
            var picked: [NotesPickedFile] = []
            for url in urls {
                let values = try? url.resourceValues(forKeys: [.fileSizeKey, .contentTypeKey])
                let reportedSize = values?.fileSize ?? -1
                let type = values?.contentType ?? UTType(filenameExtension: url.pathExtension)
                let mime = type?.preferredMIMEType ?? "application/octet-stream"
                let isImage = type?.conforms(to: .image) == true || mime.hasPrefix("image/")
                let maxRead = min(budget, isImage ? 25 * 1024 * 1024 : 22 * 1024)
                var encoded: String?
                var actualSize = max(0, reportedSize)
                if maxRead > 0, reportedSize <= maxRead, let bytes = Self.readBounded(url, maxBytes: maxRead) {
                    budget -= bytes.count
                    actualSize = bytes.count
                    encoded = bytes.base64EncodedString()
                }
                picked.append(NotesPickedFile(
                    name: url.lastPathComponent,
                    mime: mime,
                    size: actualSize,
                    data: encoded,
                    localPath: url.path(percentEncoded: false),
                ))
            }
            return try encoded(picked)
        }

        @concurrent
        static func clipboardFile(_ urls: [URL]) async throws -> String? {
            for url in urls {
                let type = (try? url.resourceValues(forKeys: [.contentTypeKey]).contentType) ?? UTType(filenameExtension: url.pathExtension)
                guard let type, type.conforms(to: .image),
                      let data = readBounded(url, maxBytes: 25 * 1024 * 1024)
                else { continue }
                return try encoded(NotesPickedFile(
                    name: url.lastPathComponent, mime: type.preferredMIMEType ?? "image/png",
                    size: data.count, data: data.base64EncodedString(), localPath: url.path(percentEncoded: false),
                ))
            }
            return nil
        }

        @concurrent
        static func clipboardPNG(_ data: Data, convert: Bool = false) async throws -> String {
            let maxBytes = 25 * 1024 * 1024
            let png: Data
            if convert {
                guard let image = NSBitmapImageRep(data: data),
                      let converted = image.representation(using: .png, properties: [:])
                else { return "null" }
                png = converted
            } else {
                png = data
            }
            guard png.count <= maxBytes else { return "null" }
            return try encoded(NotesPickedFile(
                name: "image.png", mime: "image/png", size: png.count, data: png.base64EncodedString(), localPath: nil,
            ))
        }

        nonisolated static func encoded(_ value: some Encodable) throws -> String {
            try String(decoding: JSONEncoder().encode(value), as: UTF8.self)
        }
    }
#endif

#if os(macOS)
    extension NSView {
        var notesWebView: WKWebView? {
            if let view = self as? WKWebView, view.url?.scheme == NotesPage.scheme {
                return view
            }
            for subview in subviews {
                if let found = subview.notesWebView {
                    return found
                }
            }
            return nil
        }
    }
#endif
