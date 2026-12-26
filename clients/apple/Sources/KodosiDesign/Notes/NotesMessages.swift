#if os(macOS)
    import AppKit
#else
    import UIKit
#endif
import WebKit

private struct NotesSharePayload: Decodable {
    let text: String
}

struct NotesFilePayload: Decodable {
    let name: String
    let data: String
}

@MainActor
final class NotesMessages: NSObject, WKScriptMessageHandler, WKScriptMessageHandlerWithReply {
    static let names = ["notes", "finished", "ready", "close", "copy", "newSession", "share", "saveFile", "openUrl"]
    static let requests = ["openChat", "pickFile", "readClipboardImage", "importMarkdown", "showFile"]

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
        case "openChat":
            return actions.openChat(message.body as? String)
        #if os(macOS)
            case "pickFile", "importMarkdown":
                return try await NotesFiles.pick(markdown: message.name == "importMarkdown", most: message.body as? Int ?? 0)
            case "readClipboardImage":
                return try await NotesFiles.pasted()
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
