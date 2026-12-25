import Foundation

final class ProjectCommandLog: @unchecked Sendable {
    private let lock = NSLock()
    private let changes = AsyncStream<Void>.makeStream(bufferingPolicy: .bufferingNewest(1))
    private var values: [[String: Any]] = []

    func append(_ data: Data) {
        guard let value = try? JSONSerialization.jsonObject(with: data) as? [String: Any] else { return }
        lock.withLock { values.append(value) }
        changes.continuation.yield()
    }

    /// Notes a frame of a pipe beside the commands.
    func append(_ frame: Data, to pipe: String) {
        lock.withLock { values.append(["type": "frame", "pipe": pipe, "data": frame]) }
        changes.continuation.yield()
    }

    func next(_ type: String) async throws -> [String: Any] {
        if let found = take(type) { return found }
        for await _ in changes.stream {
            if let found = take(type) { return found }
        }
        throw CancellationError()
    }

    func take(_ type: String) -> [String: Any]? {
        lock.withLock {
            guard let index = values.firstIndex(where: { $0["type"] as? String == type }) else { return nil }
            return values.remove(at: index)
        }
    }
}
