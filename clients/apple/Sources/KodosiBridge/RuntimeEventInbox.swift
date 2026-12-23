import Foundation
import KodosiKit
import os
import Synchronization

/// The runtime's events in their order, until the app reads them. When they do not fit, the app fell behind: it drops
/// what waits and asks for its state again.
public final class RuntimeEventInbox: Sendable {
    public struct Drop: Equatable, Sendable {
        public var events = 0
        public var bytes = 0
    }

    private struct State {
        var events: [Data] = []
        var bytes = 0
        var dropped: Drop?
    }

    private let state = Mutex(State())
    private let arrivals = AsyncStream<Void>.makeStream(bufferingPolicy: .bufferingNewest(1))
    private let maximumBytes: Int
    private let maximumCount: Int

    public init(maximumBytes: Int = 64 * 1024 * 1024, maximumCount: Int = 4096) {
        self.maximumBytes = maximumBytes
        self.maximumCount = maximumCount
    }

    public func push(_ data: Data) {
        state.withLock { state in
            state.events.append(data)
            state.bytes += data.count
            guard state.events.count > maximumCount || state.bytes > maximumBytes else { return }
            var drop = state.dropped ?? Drop()
            drop.events += state.events.count
            drop.bytes += state.bytes
            state = State(dropped: drop)
        }
        arrivals.continuation.yield()
    }

    /// What arrived since the last call, and what was dropped before it.
    public func take() -> (dropped: Drop?, events: [Data]) {
        state.withLock { state in
            defer { state = State() }
            return (state.dropped, state.events)
        }
    }

    @MainActor
    func consume(commandSink: CommandSink, receive: @MainActor (RuntimeEvent) throws -> Void) async {
        var lastFault: String?
        for await _ in arrivals.stream {
            let (dropped, events) = take()
            if let dropped {
                Self.log("The app fell behind the runtime's events and dropped \(dropped.events) of them, \(dropped.bytes) bytes, "
                    + "so it asks for its state again.", level: KODOSI_LOG_WARNING)
                commandSink.abandonPending()
                commandSink.send("app.resync")
            }
            for data in events {
                var type: String?
                do {
                    let event = try await Self.decode(data)
                    guard !Task.isCancelled else { return }
                    type = event.type
                    try receive(event)
                } catch {
                    let fault = "The app could not read \(type.map { "the event \($0)" } ?? "an event"): \(Self.reason(error))"
                    if fault != lastFault {
                        lastFault = fault
                        Self.log(fault, level: KODOSI_LOG_ERROR)
                    }
                }
            }
        }
    }

    @concurrent
    private static func decode(_ data: Data) async throws -> RuntimeEvent {
        try JSONDecoder().decode(RuntimeEvent.self, from: data)
    }

    private static func reason(_ error: any Error) -> String {
        guard let error = error as? DecodingError else { return String(describing: error) }
        var path: [any CodingKey] = []
        let context: DecodingError.Context
        switch error {
        case let .typeMismatch(_, found), let .valueNotFound(_, found), let .dataCorrupted(found):
            context = found
        case let .keyNotFound(key, found):
            context = found
            path = [key]
        @unknown default:
            return String(describing: error)
        }
        let place = (context.codingPath + path).map { $0.intValue.map(String.init) ?? $0.stringValue }.joined(separator: ".")
        return place.isEmpty ? context.debugDescription : "\(place): \(context.debugDescription)"
    }

    private static func log(_ line: String, level: some BinaryInteger) {
        Logger.runtime.log(level: Int32(level) == Int32(KODOSI_LOG_ERROR) ? .error : .default, "\(line, privacy: .public)")
        var line = line
        line.withUTF8 { _ = kodosi_log(Int32(level), $0.baseAddress, UInt($0.count)) }
    }
}
