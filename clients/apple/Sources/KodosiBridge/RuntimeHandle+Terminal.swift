import Foundation
import KodosiKit
import os
import Synchronization

/// One view's subscription to a terminal. A later one for the same session takes its place.
public struct TerminalSubscription: Hashable, Sendable {
    private static let latest = Mutex<UInt64>(0)

    public let session: String
    public let id: String
    public let generation: UInt64

    public init(to session: String) {
        self.session = session
        id = UUIDv7.generate()
        generation = Self.latest.withLock { latest in
            latest += 1
            return latest
        }
    }

    init?(_ session: UnsafePointer<CChar>?, _ id: UnsafePointer<CChar>?, _ generation: UInt64) {
        guard let session, let id else { return nil }
        self.session = String(cString: session)
        self.id = String(cString: id)
        self.generation = generation
    }
}

/// What the runtime tells the view of a terminal, on the runtime's own threads.
public struct TerminalReceiver: Sendable {
    let data: @Sendable (Data) -> Void
    let control: @Sendable (Data) -> Void
    let checkpoint: @Sendable (_ snapshot: Span<UInt8>, _ console: Bool, _ columns: UInt16, _ rows: UInt16) -> Int32
    let refused: @Sendable (String) -> Void

    public init(
        data: @escaping @Sendable (Data) -> Void, control: @escaping @Sendable (Data) -> Void,
        checkpoint: @escaping @Sendable (_ snapshot: Span<UInt8>, _ console: Bool, _ columns: UInt16, _ rows: UInt16) -> Int32,
        refused: @escaping @Sendable (String) -> Void,
    ) {
        self.data = data
        self.control = control
        self.checkpoint = checkpoint
        self.refused = refused
    }
}

final class TerminalSubscriptions: Sendable {
    private struct Entry {
        let subscription: TerminalSubscription
        let receiver: TerminalReceiver
        var accepted = false
    }

    private let entries = Mutex<[String: Entry]>([:])

    subscript(subscription: TerminalSubscription) -> TerminalReceiver? {
        entries.withLock { $0[subscription.session].flatMap { $0.subscription == subscription ? $0.receiver : nil } }
    }

    func add(_ subscription: TerminalSubscription, _ receiver: TerminalReceiver) {
        entries.withLock { $0[subscription.session] = Entry(subscription: subscription, receiver: receiver) }
    }

    func remove(_ subscription: TerminalSubscription) -> Bool {
        entries.withLock { entries in
            guard entries[subscription.session]?.subscription == subscription else { return false }
            entries[subscription.session] = nil
            return true
        }
    }

    func accept(_ subscription: TerminalSubscription) {
        entries.withLock { entries in
            if entries[subscription.session]?.subscription == subscription {
                entries[subscription.session]?.accepted = true
            }
        }
    }

    /// The one to tell, unless the runtime took the subscription before or another one replaced it.
    func refuse(_ subscription: TerminalSubscription) -> TerminalReceiver? {
        entries.withLock { entries in
            guard let entry = entries[subscription.session], entry.subscription == subscription, !entry.accepted else { return nil }
            entries[subscription.session] = nil
            return entry.receiver
        }
    }

    func removeAll() {
        entries.withLock { $0.removeAll() }
    }
}

public extension RuntimeHandle {
    func connectTerminal(_ subscription: TerminalSubscription, _ receiver: TerminalReceiver) {
        terminals.add(subscription, receiver)
        Task { await connect(subscription) }
    }

    private func connect(_ subscription: TerminalSubscription) async {
        var waits: [Duration] = [.milliseconds(5), .milliseconds(10), .milliseconds(20), .milliseconds(40)]
        while terminals[subscription] != nil {
            let result = call { kodosi_terminal_connect($0, subscription.session, subscription.id, subscription.generation) }
                ?? Int32(KODOSI_FFI_RUNTIME_STOPPED)
            if result == Int32(KODOSI_FFI_OK) {
                // The view can have gone while the runtime took its subscription.
                if terminals[subscription] == nil { end(subscription) }
                return
            }
            guard result == Int32(KODOSI_FFI_BUSY), !waits.isEmpty else { return refuse(subscription, result) }
            try? await Task.sleep(for: waits.removeFirst())
        }
    }

    private func refuse(_ subscription: TerminalSubscription, _ result: Int32) {
        Logger.terminal.error("The runtime refused a terminal: \(result)")
        terminals.refuse(subscription)?
            .refused(RuntimeError.words(for: result) ?? String(localized: "The session could not connect.", bundle: .module))
    }

    func refreshTerminal(_ subscription: TerminalSubscription) {
        guard terminals[subscription] != nil else { return }
        let result = call { kodosi_terminal_refresh($0, subscription.session, subscription.id, subscription.generation) }
        if result != Int32(KODOSI_FFI_OK) {
            Logger.terminal.error("The runtime did not send a terminal's screen again: \(result ?? Int32(KODOSI_FFI_RUNTIME_STOPPED))")
        }
    }

    func disconnectTerminal(_ subscription: TerminalSubscription) {
        if terminals.remove(subscription) { end(subscription) }
    }

    private func end(_ subscription: TerminalSubscription) {
        call { kodosi_terminal_disconnect($0, subscription.session, subscription.id, subscription.generation) }
    }

    /// Gives a terminal what a person typed. Nil when the runtime does not run.
    func type(_ data: Data, in subscription: TerminalSubscription, incarnation: String) -> Int32? {
        call { handle in
            data.withUnsafeBytes { bytes in
                kodosi_terminal_input(
                    handle, subscription.session, incarnation, subscription.id, subscription.generation,
                    bytes.bindMemory(to: UInt8.self).baseAddress, UInt(bytes.count),
                )
            }
        }
    }
}

extension RuntimeHandle {
    static let onTerminalData: kodosi_terminal_data_cb_t = { session, id, generation, _, bytes, len, ud in
        autoreleasepool {
            guard let bytes, let subscription = TerminalSubscription(session, id, generation),
                  let receiver = resolve(ud)?.terminals[subscription] else { return }
            receiver.data(Data(bytes: bytes, count: Int(len)))
        }
    }

    static let onTerminalControl: kodosi_terminal_control_cb_t = { session, id, generation, json, len, ud in
        autoreleasepool {
            guard len <= KODOSI_TERMINAL_CONTROL_MAX_BYTES, let json, let subscription = TerminalSubscription(session, id, generation),
                  let receiver = resolve(ud)?.terminals[subscription] else { return }
            receiver.control(Data(bytes: json, count: Int(len)))
        }
    }

    static let onTerminalCheckpoint: kodosi_terminal_checkpoint_cb_t = { session, id, generation, _, rows, cols, console, bytes, len, ud in
        autoreleasepool {
            guard rows > 0, cols > 0, len > 0, len <= KODOSI_TERMINAL_SNAPSHOT_MAX_BYTES,
                  let bytes, let subscription = TerminalSubscription(session, id, generation), let runtime = resolve(ud)
            else { return Int32(KODOSI_FFI_TERMINAL_CHECKPOINT_REJECTED) }
            guard let receiver = runtime.terminals[subscription] else { return Int32(KODOSI_FFI_STALE_SUBSCRIPTION) }
            return receiver.checkpoint(UnsafeBufferPointer(start: bytes, count: Int(len)).span, console, cols, rows)
        }
    }

    static let onTerminalConnectResult: kodosi_terminal_connect_result_cb_t = { session, id, generation, result, ud in
        autoreleasepool {
            guard let subscription = TerminalSubscription(session, id, generation), let runtime = resolve(ud) else { return }
            if result == Int32(KODOSI_FFI_OK) {
                runtime.terminals.accept(subscription)
            } else {
                runtime.refuse(subscription, result)
            }
        }
    }
}
