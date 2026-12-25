import Foundation
import KodosiBridge
import KodosiKit
import Synchronization

/// A terminal's line to the runtime, from its first screen until it closes. It takes typing only while a view that may
/// type shows the terminal's present screen.
public final class TerminalConnection: Sendable {
    private static let latest = Mutex<UInt64>(0)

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
    }

    /// The number that the runtime knows it by.
    public let view = latest.withLock { latest in
        latest += 1
        return latest
    }

    private let state = Mutex(State())
    private let send: @Sendable (Data, UInt64) -> Int32?
    private let failed: @Sendable (String) -> Void

    init(send: @escaping @Sendable (Data, UInt64) -> Int32?, failed: @escaping @Sendable (String) -> Void) {
        self.send = send
        self.failed = failed
    }

    public var isOpen: Bool {
        state.withLock { $0.open }
    }

    public var takesInput: Bool {
        state.withLock { $0.open && $0.restored && !$0.views.isEmpty }
    }

    /// What the runtime must do for a new surface, or nil when it is not new.
    func attach(_ surface: UInt64) -> Attachment? {
        state.withLock { state in
            guard state.open, surface > state.surface else { return nil }
            let first = state.surface == 0
            state.surface = surface
            state.restored = false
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
            } else {
                state.views.remove(view)
            }
        }
    }

    /// True for the one who closes it.
    @discardableResult
    func close() -> Bool {
        state.withLock { state in
            defer { state.open = false }
            return state.open
        }
    }

    public func type(_ data: Data) {
        guard takesInput, !data.isEmpty else { return }
        let result = send(data, view)
        if result != Int32(KODOSI_FFI_OK) { failed(Self.words(for: result)) }
    }

    private static func words(for result: Int32?) -> String {
        switch result {
        case Int32(KODOSI_FFI_PAYLOAD_TOO_LARGE): ProductInput.pasteTooLarge
        case Int32(KODOSI_FFI_BUSY):
            String(localized: "This terminal still waits for earlier typing. Kodosi did not send your paste.", bundle: .module)
        case let code?: RuntimeError.words(for: code)
        case nil: String(localized: "Kodosi stopped before it sent your typing.", bundle: .module)
        }
    }
}
