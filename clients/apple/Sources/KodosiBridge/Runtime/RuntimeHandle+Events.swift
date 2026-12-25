import Foundation
import KodosiKit
import os

extension RuntimeHandle {
    /// Gives the runtime's events to the app in their order. `arrivals` says that some wait.
    @MainActor
    func consume(_ arrivals: AsyncStream<Void>, receive: @MainActor (RuntimeEvent) throws -> Void) async {
        let life = currentLife
        var lastFault: String?
        for await _ in arrivals {
            while let next = await nextEvent(in: life) {
                guard !Task.isCancelled else { return }
                var type: String?
                do {
                    let event = try next.get()
                    type = event.type
                    try receive(event)
                } catch {
                    let fault = "The app could not read \(type.map { "the event \($0)" } ?? "an event"): \(Self.reason(error))"
                    if fault != lastFault {
                        lastFault = fault
                        Self.log(fault)
                    }
                }
            }
        }
    }

    /// Nil when none waits. A long event takes a while to decode, and the app goes on meanwhile.
    @concurrent
    private func nextEvent(in life: UInt64?) async -> Result<RuntimeEvent, any Error>? {
        let json = call(in: life) { runtime in runtimeAnswer { kodosi_next_event(runtime, $0, $1) } }
        guard let json = json ?? nil, !json.isEmpty else { return nil }
        return Result { try RuntimeEvent(json) }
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

    private static func log(_ line: String) {
        Logger.runtime.error("\(line, privacy: .public)")
        var line = line
        line.withUTF8 { _ = kodosi_log(KODOSI_LOG_ERROR, $0.baseAddress, UInt($0.count)) }
    }
}
