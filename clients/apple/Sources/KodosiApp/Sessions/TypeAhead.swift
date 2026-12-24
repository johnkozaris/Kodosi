import Foundation
import Observation

/// What a person types at a session that they picked, until the session can take it. It goes in as a whole or not at all: a
/// command that lost its first letters could still run.
@MainActor
@Observable
public final class TypeAhead<Key> {
    /// After this time nobody expects their words to arrive.
    private static var patience: Duration { .seconds(2) }
    /// Who stops typing for this time begins a new line.
    private static var pause: TimeInterval { 1 }
    private static var most: Int { 256 }

    /// The session that the keys wait for.
    public private(set) var session: String?
    /// Nil once it took too long.
    @ObservationIgnored private var keys: [Key]?
    /// The line that the person types, until it ends. It is lost when a key of it went nowhere.
    @ObservationIgnored private var line: (last: TimeInterval, lost: Bool)?
    @ObservationIgnored private var arrived = false
    @ObservationIgnored private var expiry: Task<Void, Never>?

    public init() {}

    public func hold(for session: String) {
        guard self.session != session || keys == nil else { return }
        let line = self.session == session ? line : nil
        drop()
        self.session = session
        self.line = line
        keys = []
        expiry = Task { [weak self] in
            try? await Task.sleep(for: Self.patience)
            if !Task.isCancelled { self?.giveUp() }
        }
    }

    /// The session that the person types in takes no keys until its connection is back. What they type there goes nowhere, and
    /// so does the rest of that line.
    public func lose(for session: String) {
        guard keys == nil else { return }
        hold(for: session)
        giveUp()
    }

    /// The session that the person started has its name now, or did not start.
    public func follow(_ started: String, to session: String?) {
        guard self.session == started else { return }
        if session == nil { drop() } else { self.session = session }
    }

    /// True when the key goes no further: it waits, or its line is lost.
    public func takes(_ key: Key, at time: TimeInterval, endsLine: Bool) -> Bool {
        guard session != nil else { return false }
        let lost = line.map { $0.lost && time - $0.last < Self.pause } ?? false
        let waits = keys != nil && !lost
        line = endsLine ? nil : (time, !waits)
        if waits {
            keys?.append(key)
            if keys?.count == Self.most { giveUp() }
            return true
        }
        guard arrived else { return keys != nil }
        if endsLine || !lost { drop() }
        return lost
    }

    /// The session has the keyboard now. Answers with the keys that it gets first, unless it must not get them.
    public func arrive(at session: String, takes: Bool = true) -> [Key] {
        guard self.session == session else { return [] }
        if !takes { giveUp() }
        if line?.lost == true {
            arrived = true
            keys = nil
            return []
        }
        defer { drop() }
        return keys ?? []
    }

    /// The person turned to something else. What they type next begins a new line.
    public func interrupt() {
        giveUp()
        line = nil
        if arrived { drop() }
    }

    public func drop() {
        giveUp()
        session = nil
        line = nil
        arrived = false
    }

    /// Too late for what was typed so far.
    func giveUp() {
        expiry?.cancel()
        expiry = nil
        keys = nil
        line?.lost = true
    }
}
