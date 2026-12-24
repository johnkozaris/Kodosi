import Foundation
import KodosiKit
import os
import Synchronization

public final class RuntimeHandle: Sendable {
    /// The runtime that runs now. Each start is a new life, and a call for an earlier one does nothing.
    private struct Life {
        var address: UInt = 0
        var number: UInt64 = 0
    }

    private let life = Mutex(Life())
    private let inbox = Mutex(RuntimeEventInbox())
    let terminals = TerminalSubscriptions()
    public let videoPipes = VideoPipes()
    #if os(iOS)
        let talkSpeaker = TalkSpeakerSlot()
    #endif
    @MainActor private var retainedSelf: Unmanaged<RuntimeHandle>?
    @MainActor private var startGeneration: UInt64 = 0
    @MainActor private var starting = false
    @MainActor private var eventTask: Task<Void, Never>?

    public init() {
        videoPipes.attach(self)
    }

    public var isRunning: Bool {
        currentLife != nil
    }

    @MainActor public var active: Bool {
        starting || isRunning
    }

    var currentLife: UInt64? {
        life.withLock { $0.address == 0 ? nil : $0.number }
    }

    /// Calls the runtime, unless it does not run or started again since `number`.
    @discardableResult
    func call<T>(in number: UInt64? = nil, _ body: (UnsafeMutableRawPointer) -> T) -> T? {
        let address = life.withLock { number == nil || number == $0.number ? $0.address : 0 }
        return UnsafeMutableRawPointer(bitPattern: address).map(body)
    }

    public static let expectedFFIABIVersion: Int32 = 20

    public static let expectedProtocolVersion: UInt32 = 167

    public enum StartOutcome: Equatable {
        case started
        case incompatibleRuntime
        case failed(RuntimeStartFailure?)
    }

    @MainActor
    public func start(commandSink: CommandSink, receive: @escaping @MainActor (RuntimeEvent) throws -> Void,
                      completion: @escaping @MainActor (StartOutcome) -> Void)
    {
        guard Int32(KODOSI_FFI_ABI_VERSION) == Self.expectedFFIABIVersion,
              kodosi_abi_version() == UInt32(Self.expectedFFIABIVersion),
              kodosi_protocol_version() == Self.expectedProtocolVersion
        else {
            Logger.runtime.error("The embedded runtime does not match this app's ABI and protocol.")
            completion(.incompatibleRuntime)
            return
        }
        guard !starting else { completion(.failed(nil)); return }
        if isRunning {
            completion(.started); return
        }
        starting = true
        let inbox = RuntimeEventInbox()
        self.inbox.withLock { $0 = inbox }
        startGeneration &+= 1
        let generation = startGeneration
        _ = kodosi_set_language(AppLanguage.current)
        DispatchQueue.global(qos: .userInitiated).async { [self] in
            let retained = Unmanaged.passRetained(self)
            var callbacks = kodosi_callbacks_t(
                on_event: Self.onEvent,
                on_terminal_data: Self.onTerminalData,
                on_terminal_control: Self.onTerminalControl,
                on_terminal_connect_result: Self.onTerminalConnectResult,
                on_terminal_checkpoint: Self.onTerminalCheckpoint,
                on_video_frame: Self.onVideoFrame,
                on_video_message: Self.onVideoMessage,
                on_video_stale: Self.onVideoStale,
                on_video_sound: Self.onVideoSound,
                on_video_detail: Self.onVideoDetail,
            )
            let handle = withUnsafePointer(to: &callbacks) {
                kodosi_start($0, UInt(MemoryLayout<kodosi_callbacks_t>.size), retained.toOpaque())
            }
            let address = handle.map { UInt(bitPattern: $0) }
            let failure = handle == nil ? RuntimeStartFailure.last() : nil
            Task { @MainActor [self] in
                starting = false
                guard generation == startGeneration else {
                    DispatchQueue.global(qos: .userInitiated).async {
                        if let address {
                            kodosi_stop(UnsafeMutableRawPointer(bitPattern: address))
                        }
                        retained.release()
                    }
                    return
                }
                guard let address else {
                    retained.release()
                    completion(.failed(failure))
                    return
                }
                retainedSelf = retained
                life.withLock { $0 = Life(address: address, number: $0.number + 1) }
                commandSink.transport = { [weak self] data in
                    self?.call { handle in
                        data.withUnsafeBytes { bytes in
                            kodosi_send_command(handle, bytes.bindMemory(to: UInt8.self).baseAddress, UInt(data.count))
                        }
                    }
                }
                // The runtime can deliver its first snapshot during kodosi_start. Drain it
                // only once the transport is ready for commands sent in response.
                eventTask = Task(name: "Runtime events") {
                    await inbox.consume(commandSink: commandSink, receive: receive)
                }
                completion(.started)
            }
        }
    }

    @MainActor
    public func stop(completion: @escaping @MainActor () -> Void = {}) {
        startGeneration &+= 1
        eventTask?.cancel()
        eventTask = nil
        let address = life.withLock { life in
            defer { life.address = 0 }
            return life.address
        }
        #if os(iOS)
            talkPlayEnded()
        #endif
        terminals.removeAll()
        guard address != 0 else {
            completion()
            return
        }
        let retained = retainedSelf
        retainedSelf = nil

        Logger.runtime.info("Stopping Rust runtime...")
        DispatchQueue.global(qos: .userInitiated).async {
            kodosi_stop(UnsafeMutableRawPointer(bitPattern: address))
            Task { @MainActor in
                Logger.runtime.info("Rust runtime stopped")
                retained?.release()
                completion()
            }
        }
    }

    static func resolve(_ ud: UnsafeMutableRawPointer?) -> RuntimeHandle? {
        guard let ud else { return nil }
        return Unmanaged<RuntimeHandle>.fromOpaque(ud).takeUnretainedValue()
    }

    /// These FFI callbacks run on Rust runtime threads, which have no autorelease pool.
    private static let onEvent: kodosi_event_cb_t = { json, len, ud in
        autoreleasepool {
            guard len <= KODOSI_MAX_FRAME_BYTES, let json, let runtime = resolve(ud) else { return }
            runtime.inbox.withLock { $0 }.push(Data(bytes: json, count: Int(len)))
        }
    }
}
