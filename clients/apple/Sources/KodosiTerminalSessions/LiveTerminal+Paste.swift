import Foundation
import KodosiBridge
import KodosiKit

/// How far a pasted file is on its way to the session's computer.
private struct FileNews: Decodable {
    let name: String
    let state: String
    let sent: UInt64
    let total: UInt64
    let message: String?
}

extension LiveTerminal {
    #if os(macOS)
        func paste(files: [URL]) {
            Task { await send(files) }
        }
    #else
        func paste(files items: [NSItemProvider]) {
            let files = items.filter { $0.pictureType != nil || $0.fileType != nil }
            let words = items.filter { $0.pictureType == nil && $0.fileType == nil }
            let most = Int(KODOSI_PASTE_MAX_FILES)
            guard files.count <= most else {
                inputError = String(localized: "Kodosi sends up to \(most) files at a time to a session of another computer.", bundle: .module)
                return
            }
            Task {
                var said: [String] = []
                for item in words {
                    if let text = await FileCopy.words(of: item) {
                        said.append(text)
                    }
                }
                var pictures: [Data] = []
                var copies: [URL] = []
                defer { FileCopy.remove(copies) }
                do {
                    for item in files {
                        if item.pictureType != nil {
                            try await pictures.append(ready(FileCopy.picture(of: item)))
                        } else {
                            try await copies.append(FileCopy.make(of: item))
                        }
                    }
                } catch {
                    inputError = error.localizedDescription
                    return
                }
                await send(copies, pictures: pictures, text: said.joined(separator: " ").trimmingCharacters(in: .whitespacesAndNewlines))
            }
        }
    #endif

    func paste(picture: Data) {
        Task {
            do {
                try await send([], pictures: [ready(picture)])
            } catch {
                inputError = error.localizedDescription
            }
        }
    }

    private func ready(_ picture: Data) async throws -> Data {
        guard let ready = await AgentPicture.ready(picture) else {
            throw RuntimeError.operation(String(localized: "Kodosi cannot read this picture.", bundle: .module))
        }
        return ready
    }

    private func send(_ files: [URL], pictures: [Data] = [], text: String = "") async {
        guard !files.isEmpty || !pictures.isEmpty || !text.isEmpty else { return }
        do {
            try await commands.paste(into: session, incarnation: incarnation, text: text, pictures: pictures, files: files)
        } catch {
            inputError = error.localizedDescription
        }
    }

    func follow(file event: RuntimeEvent) throws {
        let news = try event.decoded(as: FileNews.self)
        switch news.state {
        case "sending":
            file = TerminalFile(name: news.name, sent: news.sent, total: news.total, arrived: false)
        case "sent":
            let arrived = TerminalFile(name: news.name, sent: news.total, total: news.total, arrived: true)
            file = arrived
            Task {
                try? await Task.sleep(for: .seconds(2))
                if file == arrived { file = nil }
            }
        default:
            file = nil
            inputError = news.message
        }
    }
}
