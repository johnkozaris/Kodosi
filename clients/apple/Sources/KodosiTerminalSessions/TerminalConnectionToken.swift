import Foundation
import KodosiBridge
import Synchronization

public final class TerminalConnectionToken: Sendable {
    enum Attachment {
        case connect
        case refresh
    }

    private struct State {
        var active = true
        var inputViews: Set<UUID> = []
        var visit: UInt64 = 0
        var surface: UInt64 = 0
        var restored = false
    }

    private static let generation = Mutex<UInt64>(0)

    private let state = Mutex(State())
    public let subscriptionId: String
    public let subscriptionGeneration: UInt64

    public init() {
        subscriptionId = UUIDv7.generate()
        subscriptionGeneration = Self.nextGeneration()
    }

    public var isActive: Bool {
        state.withLock { $0.active }
    }

    public var canSendInput: Bool {
        inputVisit != nil
    }

    var inputVisit: UInt64? {
        state.withLock { $0.active && $0.restored && !$0.inputViews.isEmpty ? $0.visit : nil }
    }

    func attach(_ generation: UInt64) -> Attachment? {
        state.withLock {
            guard $0.active, generation > $0.surface else { return nil }
            let first = $0.surface == 0
            $0.surface = generation
            $0.restored = false
            if !first { endInput(&$0) }
            return first ? .connect : .refresh
        }
    }

    func restored(_ generation: UInt64) -> Bool {
        state.withLock {
            guard $0.active, generation != 0, $0.surface == generation else { return false }
            $0.restored = true
            return true
        }
    }

    public func setInputAllowed(_ allowed: Bool, by view: UUID) {
        state.withLock {
            guard $0.active else { return }
            if allowed {
                $0.inputViews.insert(view)
            } else if $0.inputViews.remove(view) != nil, $0.inputViews.isEmpty {
                endInput(&$0)
            }
        }
    }

    @discardableResult
    public func deactivate() -> Bool {
        state.withLock {
            guard $0.active else { return false }
            $0.active = false
            endInput(&$0)
            return true
        }
    }

    /// Input admitted before a detach cannot become valid by reattaching the same terminal.
    private func endInput(_ state: inout State) {
        state.visit &+= 1
        TerminalInputQueue.shared.cancel(subscriptionId: subscriptionId)
    }

    private static func nextGeneration() -> UInt64 {
        generation.withLock {
            precondition($0 < UInt64.max, "terminal subscription generation exhausted")
            $0 += 1
            return $0
        }
    }
}
