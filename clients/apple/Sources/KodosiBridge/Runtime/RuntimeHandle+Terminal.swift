import Foundation
import KodosiKit
import os
import Synchronization

/// What the runtime tells a view of a terminal, on the runtime's own threads.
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

/// The views of terminals that the app has open, by the number that it gave each of them.
final class TerminalViews: Sendable {
    private let open = Mutex<[UInt64: TerminalReceiver]>([:])

    subscript(view: UInt64) -> TerminalReceiver? {
        open.withLock { $0[view] }
    }

    func add(_ view: UInt64, _ receiver: TerminalReceiver) {
        open.withLock { $0[view] = receiver }
    }

    @discardableResult
    func remove(_ view: UInt64) -> TerminalReceiver? {
        open.withLock { $0.removeValue(forKey: view) }
    }

    func removeAll() {
        open.withLock { $0.removeAll() }
    }
}

public extension RuntimeHandle {
    func connectTerminal(_ view: UInt64, to session: String, _ receiver: TerminalReceiver) {
        terminals.add(view, receiver)
        let result = call { kodosi_terminal_connect($0, session, view) } ?? Int32(KODOSI_FFI_RUNTIME_STOPPED)
        if result != Int32(KODOSI_FFI_OK) { refuse(view, result) }
    }

    private func refuse(_ view: UInt64, _ code: Int32) {
        let words = RuntimeError.words(for: code)
        Logger.terminal.error("The runtime refused a terminal: \(words, privacy: .public)")
        terminals.remove(view)?.refused(words)
    }

    func refreshTerminal(_ view: UInt64) {
        guard terminals[view] != nil else { return }
        let result = call { kodosi_terminal_refresh($0, view) }
        if result != Int32(KODOSI_FFI_OK) {
            Logger.terminal.error("The runtime did not send a terminal's screen again: \(result ?? Int32(KODOSI_FFI_RUNTIME_STOPPED))")
        }
    }

    func disconnectTerminal(_ view: UInt64) {
        guard terminals.remove(view) != nil else { return }
        call { kodosi_terminal_disconnect($0, view) }
    }

    /// Gives a terminal what a person typed. Nil when the runtime does not run.
    func type(_ data: Data, in view: UInt64) -> Int32? {
        call { handle in
            data.withUnsafeBytes { bytes in
                kodosi_terminal_input(handle, view, bytes.bindMemory(to: UInt8.self).baseAddress, UInt(bytes.count))
            }
        }
    }
}

extension RuntimeHandle {
    static let onTerminalData: kodosi_terminal_data_cb_t = { view, bytes, len, ud in
        autoreleasepool {
            guard let bytes, let receiver = resolve(ud)?.terminals[view] else { return }
            receiver.data(Data(bytes: bytes, count: Int(len)))
        }
    }

    static let onTerminalControl: kodosi_terminal_control_cb_t = { view, json, len, ud in
        autoreleasepool {
            guard let json, let receiver = resolve(ud)?.terminals[view] else { return }
            receiver.control(Data(bytes: json, count: Int(len)))
        }
    }

    static let onTerminalCheckpoint: kodosi_terminal_checkpoint_cb_t = { view, rows, cols, console, bytes, len, ud in
        autoreleasepool {
            guard let bytes, let receiver = resolve(ud)?.terminals[view] else { return Int32(KODOSI_FFI_STALE) }
            return receiver.checkpoint(UnsafeBufferPointer(start: bytes, count: Int(len)).span, console, cols, rows)
        }
    }

    static let onTerminalConnectResult: kodosi_terminal_connect_result_cb_t = { view, result, ud in
        autoreleasepool {
            if result != Int32(KODOSI_FFI_OK) { resolve(ud)?.refuse(view, result) }
        }
    }
}
