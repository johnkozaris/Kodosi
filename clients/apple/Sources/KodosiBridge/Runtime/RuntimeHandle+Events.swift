import Foundation
import KodosiKit
import os

extension RuntimeHandle {
    /// Gives the app what the runtime says, in its order. `arrivals` says that something waits.
    @MainActor
    func consume(_ arrivals: AsyncStream<Void>, receive: @MainActor (RuntimeNews) throws -> Void) async {
        let life = currentLife
        var lastFault: String?
        for await _ in arrivals {
            while case let batch = await batch(in: life), !batch.isEmpty {
                for next in batch {
                    guard !Task.isCancelled else { return }
                    var type: String?
                    do {
                        let news = try next.get()
                        if case let .event(event) = news { type = event.type }
                        try receive(news)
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
    }

    /// What waits, up to so much. The app draws again after each piece of work that it gets, so with one event at a time
    /// a window that draws slowly falls behind. A long event takes a while to decode, and the app goes on meanwhile.
    @concurrent
    private func batch(in life: UInt64?) async -> [Result<RuntimeNews, any Error>] {
        var batch: [Result<RuntimeNews, any Error>] = []
        while batch.count < 64, let next = next(in: life) {
            batch.append(next)
        }
        return batch
    }

    private func next(in life: UInt64?) -> Result<RuntimeNews, any Error>? {
        var pipe = [CChar](repeating: 0, count: Int(KODOSI_PIPE_NAME_BYTES))
        let answer = call(in: life) { runtime in runtimeAnswer { kodosi_next_event(runtime, &pipe, $0, $1) } }
        guard let bytes = answer ?? nil, !bytes.isEmpty else { return nil }
        guard pipe[0] == 0 else { return .success(.frame(bytes, pipe: String(runtime: pipe))) }
        return Result { try .event(RuntimeEvent(bytes)) }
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
