import Foundation
import Observation

/// The way to the conversation of a session. It is open while somebody watches the chat.
@MainActor
@Observable
final class ChatLink {
    /// The conversation came over the link that is open now, so what shows is current.
    private(set) var isLive = false
    private(set) var failure: String?
    @ObservationIgnored private(set) var document: DocumentLink?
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
        isWatched && document == nil && opening == nil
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
        guard isLive, let document else { return false }
        if document.send(frame) { return true }
        isLive = false
        return false
    }

    private func close() {
        opening?.cancel()
        opening = nil
        document?.close()
        document = nil
        isLive = false
    }

    private func open() {
        failure = nil
        guard let document = store?.link(of: session) else { return }
        self.document = document
        document.onFrame = { [weak self, weak document] frame in
            MainActor.assumeIsolated {
                guard let document, self?.document === document else { return }
                self?.onFrame(frame)
            }
        }
        document.onNews = { [weak self, weak document] news in
            MainActor.assumeIsolated { self?.hear(news, on: document) }
        }
        opening = Task { [weak self] in
            do {
                try await document.open()
                guard let self, self.document === document, !Task.isCancelled else {
                    document.close()
                    return
                }
                opening = nil
            } catch {
                guard let self, self.document === document else {
                    document.close()
                    return
                }
                opening = nil
                self.document = nil
                if !Task.isCancelled {
                    failure = error.localizedDescription
                }
            }
        }
    }

    private func hear(_ news: DocumentLink.News, on document: DocumentLink?) {
        guard let document, self.document === document else { return }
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
