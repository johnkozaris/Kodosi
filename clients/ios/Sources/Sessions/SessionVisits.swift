import Foundation
import KodosiBridge
import KodosiDesign
import KodosiTerminalSessions
import Observation
import UIKit

/// The session that the person looks at, and the one they just left. That one stays open for a minute, so that going
/// back to it is quick.
@Observable
final class SessionVisits {
    private static let leftOpenFor: Duration = .seconds(60)

    private var watching: (id: String, surface: UUID?)? {
        didSet {
            if watching?.id != oldValue?.id { reportVisible() }
        }
    }

    var watchingSessionId: String? { watching?.id }

    /// The person has the conversation with Dosi before them.
    var showsDosi = false {
        didSet {
            if showsDosi != oldValue { reportVisible() }
        }
    }

    @ObservationIgnored let sessions: SessionStore
    @ObservationIgnored private var left: (id: String, closing: Task<Void, Never>)?
    @ObservationIgnored private var shown: [String: Set<UUID>] = [:]
    @ObservationIgnored private var memoryWarning: any NSObjectProtocol?

    init(sessions: SessionStore) {
        self.sessions = sessions
        memoryWarning = NotificationCenter.default.addObserver(
            forName: UIApplication.didReceiveMemoryWarningNotification, object: nil, queue: .main,
        ) { [weak self] _ in
            MainActor.assumeIsolated {
                self?.closeLeft()
                self?.sessions.documentPages.trimUnused()
            }
        }
    }

    isolated deinit {
        if let memoryWarning {
            NotificationCenter.default.removeObserver(memoryWarning)
        }
    }

    func reset() {
        left?.closing.cancel()
        left = nil
        shown.removeAll()
        watching = nil
    }

    func reportVisible() {
        let visible = watchingSessionId.map { [JSONValue.string($0)] } ?? []
        sessions.commands.perform("session.visible", [
            "sessionIds": .array(visible), "dosi": .bool(showsDosi), "watching": .bool(showsDosi || !visible.isEmpty), "onScreen": true,
        ])
    }

    func watch(_ sessionId: String, _ visible: Bool, on surface: UUID? = nil) {
        if visible {
            if watching?.id != sessionId || watching?.surface != surface {
                watching = (sessionId, surface)
            }
        } else if watching?.id == sessionId, watching?.surface == surface {
            watching = nil
        }
    }

    func show(_ sessionId: String, on surface: UUID) {
        shown[sessionId, default: []].insert(surface)
        guard let left, left.id == sessionId else { return }
        self.left = nil
        left.closing.cancel()
    }

    func leave(_ sessionId: String, from surface: UUID) {
        guard hide(sessionId, from: surface) else { return }
        closeLeft()
        let closing = Task { [weak self] in
            try? await Task.sleep(for: Self.leftOpenFor)
            guard !Task.isCancelled else { return }
            self?.closeLeft()
        }
        left = (sessionId, closing)
    }

    func forget(_ sessionId: String, from surface: UUID) {
        if hide(sessionId, from: surface) {
            release(sessionId)
        }
    }

    private func hide(_ sessionId: String, from surface: UUID) -> Bool {
        guard shown[sessionId]?.remove(surface) != nil, shown[sessionId]?.isEmpty == true else { return false }
        shown[sessionId] = nil
        return true
    }

    func closeLeft() {
        guard let left else { return }
        self.left = nil
        left.closing.cancel()
        release(left.id)
    }

    /// The list changed, so the session that was left can be gone.
    func settle() {
        if let left, sessions.session(left.id)?.isConnected != true {
            closeLeft()
        }
    }

    private func release(_ sessionId: String) {
        sessions.live.release(sessionId)
        sessions.disconnect(sessionId)
    }
}
