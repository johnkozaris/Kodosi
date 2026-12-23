import Foundation
import KodosiBridge
import KodosiKit
import Synchronization

public enum TerminalInputFailure: Equatable, Sendable {
    case tooLarge
    case waiting
    case runtimeUnavailable
    case rejected(code: Int32)

    var words: String {
        switch self {
        case .tooLarge: String(localized: "That paste is too large, so Kodosi did not send it.", bundle: .module)
        case .waiting: String(localized: "This terminal still waits for earlier typing. Kodosi did not send your paste.", bundle: .module)
        case .runtimeUnavailable: String(localized: "Kodosi stopped before it sent your typing.", bundle: .module)
        case let .rejected(code):
            RuntimeError.words(for: code) ?? String(localized: "Kodosi did not send your typing.", bundle: .module)
        }
    }
}

/// A terminal's line to the runtime, from its first screen until it closes. It takes typing only while a view that may
/// type shows the terminal's present screen, and sends it in order. A new line never sends what was typed on another one.
public final class TerminalConnection: Sendable {
    enum Attachment {
        case connect
        case refresh
    }

    private struct State {
        var open = true
        var views: Set<UUID> = []
        /// The native surface that shows the terminal, and whether the terminal's screen is on it.
        var surface: UInt64 = 0
        var restored = false
        /// What a person typed and the runtime did not take yet.
        var typed: [Data] = []
        var bytes = 0
        var sending = false
        /// Grows when typing ends, so that nothing of before is sent again.
        var turn: UInt64 = 0

        var takesInput: Bool {
            open && restored && !views.isEmpty
        }

        mutating func endInput() {
            turn += 1
            typed = []
            bytes = 0
        }
    }

    public static let chunkBytes = 64 * 1024

    public let subscription: TerminalSubscription
    private let state = Mutex(State())
    private let limit: Int
    private let busyDelay: Duration
    private let send: @Sendable (Data) -> Int32?
    private let failed: @Sendable (TerminalInputFailure) -> Void

    public init(
        _ subscription: TerminalSubscription, limit: Int = 8 * 1024 * 1024, busyDelay: Duration = .milliseconds(5),
        send: @escaping @Sendable (Data) -> Int32?, failed: @escaping @Sendable (TerminalInputFailure) -> Void,
    ) {
        self.subscription = subscription
        self.limit = limit
        self.busyDelay = busyDelay
        self.send = send
        self.failed = failed
    }

    public var isOpen: Bool {
        state.withLock { $0.open }
    }

    public var takesInput: Bool {
        state.withLock { $0.takesInput }
    }

    /// What the runtime must do for a new surface, or nil when it is not new.
    func attach(_ surface: UInt64) -> Attachment? {
        state.withLock { state in
            guard state.open, surface > state.surface else { return nil }
            let first = state.surface == 0
            state.surface = surface
            state.restored = false
            state.endInput()
            return first ? .connect : .refresh
        }
    }

    func restored(_ surface: UInt64) -> Bool {
        state.withLock { state in
            guard state.open, surface != 0, state.surface == surface else { return false }
            state.restored = true
            return true
        }
    }

    public func allowInput(_ allowed: Bool, by view: UUID) {
        state.withLock { state in
            if allowed {
                state.views.insert(view)
            } else if state.views.remove(view) != nil, state.views.isEmpty {
                state.endInput()
            }
        }
    }

    /// True for the one who closes it.
    @discardableResult
    func close() -> Bool {
        state.withLock { state in
            guard state.open else { return false }
            state.open = false
            state.endInput()
            return true
        }
    }

    public func type(_ data: Data) {
        var refusal: TerminalInputFailure?
        let starts = state.withLock { state in
            guard state.takesInput, !data.isEmpty else { return false }
            guard state.bytes + data.count <= limit else {
                refusal = data.count > limit ? .tooLarge : .waiting
                return false
            }
            if let last = state.typed.indices.last, state.typed[last].count + data.count <= Self.chunkBytes {
                state.typed[last].append(data)
            } else {
                state.typed.append(data)
            }
            state.bytes += data.count
            defer { state.sending = true }
            return !state.sending
        }
        if let refusal { failed(refusal) }
        if starts { Task { await sendTyped() } }
    }

    private func sendTyped() async {
        var wait = busyDelay
        while let (data, turn) = next() {
            let result = send(data)
            guard result != Int32(KODOSI_FFI_BUSY) else {
                state.withLock { state in
                    guard state.turn == turn else { return }
                    state.typed.insert(data, at: 0)
                    state.bytes += data.count
                }
                try? await Task.sleep(for: wait)
                wait = min(wait * 2, .milliseconds(250))
                continue
            }
            wait = busyDelay
            if result != Int32(KODOSI_FFI_OK) {
                // A Return after refused text could run an incomplete command.
                let current = state.withLock { state in
                    guard state.turn == turn else { return false }
                    state.endInput()
                    return true
                }
                if current { failed(result.map(TerminalInputFailure.rejected) ?? .runtimeUnavailable) }
            }
            await Task.yield()
        }
    }

    private func next() -> (data: Data, turn: UInt64)? {
        state.withLock { state in
            guard !state.typed.isEmpty else {
                state.sending = false
                return nil
            }
            let data = state.typed.removeFirst()
            state.bytes -= data.count
            return (data, state.turn)
        }
    }
}
