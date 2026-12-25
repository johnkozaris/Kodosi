import Foundation
import Observation

/// The way to the conversation of a session. It is open while somebody watches the chat.
@MainActor
@Observable
final class ChatLink {
    /// The conversation came over the link that is open now, so what shows is current.
    private(set) var isLive = false
    private(set) var failure: String?
    @ObservationIgnored private(set) var pipe: PipeLink?
    @ObservationIgnored var onFrame: (Data) -> Void = { _ in }
    @ObservationIgnored private weak var store: ChatStore?
    @ObservationIgnored private let session: String
    @ObservationIgnored private var opening: Task<Void, Never>?
    @ObservationIgnored private var watchers = 0

    init(store: ChatStore, session: String) {
        self.store = store
        self.session = session
    }

    /// False once the session left the list.
    var isListed: Bool { store != nil }
    var isWatched: Bool { watchers > 0 }

    var canReopen: Bool {
        isWatched && pipe == nil && opening == nil
    }

    func attach() {
        watchers += 1
        reopenIfNeeded()
    }

    func detach() {
        watchers -= 1
        if !isWatched { close() }
    }

    func reopenIfNeeded() {
        if canReopen { open() }
    }

    func renew() {
        close()
        reopenIfNeeded()
    }

    func retire() {
        store = nil
        close()
    }

    /// The whole conversation is here.
    func caughtUp() {
        isLive = true
        failure = nil
    }

    func send(_ frame: Data) -> Bool {
        guard isLive, let pipe else { return false }
        if pipe.send(frame) { return true }
        isLive = false
        return false
    }

    private func close() {
        opening?.cancel()
        opening = nil
        pipe?.close()
        pipe = nil
        isLive = false
    }

    private func open() {
        failure = nil
        guard let pipe = store?.link(of: session) else { return }
        self.pipe = pipe
        pipe.onFrame = { [weak self, weak pipe] frame in
            MainActor.assumeIsolated {
                guard let pipe, self?.pipe === pipe else { return }
                self?.onFrame(frame)
            }
        }
        pipe.onNews = { [weak self, weak pipe] news in
            MainActor.assumeIsolated { self?.hear(news, on: pipe) }
        }
        opening = Task { [weak self] in
            do {
                try await pipe.open()
                guard let self, self.pipe === pipe, !Task.isCancelled else {
                    pipe.close()
                    return
                }
                opening = nil
            } catch {
                guard let self, self.pipe === pipe else {
                    pipe.close()
                    return
                }
                opening = nil
                self.pipe = nil
                if !Task.isCancelled {
                    failure = error.localizedDescription
                }
            }
        }
    }

    private func hear(_ news: PipeLink.News, on pipe: PipeLink?) {
        guard let pipe, self.pipe === pipe else { return }
        switch news {
        case .open:
            isLive = false
        case let .lost(reason):
            isLive = false
            failure = reason
        case let .closed(failed):
            close()
            // A session that left the list takes its chat with it. Only a link that failed to renew says so.
            failure = failed ? RuntimeError.unavailable.localizedDescription : nil
        }
    }
}

/// What a chat asks for through its pipe.
@MainActor
extension PipeLink {
    func sendMessage(
        _ message: MessageWords, to destination: String, of conversation: String?, pictures: [Data], files: [URL],
        stillCurrent: @MainActor @Sendable () -> Bool = { true },
    ) async throws {
        guard let pipe = readyPipe, commands.account == account else { throw RuntimeError.unavailable }
        @MainActor func send(_ written: [URL]) async throws {
            guard readyPipe == pipe, commands.account == account, stillCurrent() else { throw RuntimeError.unavailable }
            _ = try await commands.request("chat.send", [
                "pipe": .string(pipe), "destination": .string(destination), "conversation": conversation.map(JSONValue.string),
                "draft": message.json, "pictures": .strings(written.map(\.path)), "files": .strings(files.map(\.path)),
            ])
        }
        if pictures.isEmpty {
            try await send([])
        } else {
            try await AgentPicture.withFiles(pictures, send)
        }
    }

    func picture(_ name: String, small: Bool) async throws -> URL {
        guard let pipe = readyPipe, commands.account == account else { throw RuntimeError.unavailable }
        let answer = try await commands.request("chat.picture", [
            "pipe": .string(pipe), "name": .string(name), "small": .bool(small),
        ])
        guard let file = answer.string("file") else {
            throw RuntimeError.invalidResponse(String(localized: "Kodosi got an incomplete answer.", bundle: .module))
        }
        return URL(filePath: file)
    }
}
