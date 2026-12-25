import KodosiKit
import Observation

/// The engine answers "busy" while one of its queues is full, and does not say when there is room again.
public enum Busy {
    /// Asks again as long as the engine is busy or not there, each time after twice as long. Eight times take a second and a quarter.
    public nonisolated(nonsending) static func retry<Answer>(_ times: Int = 8, _ ask: () async throws -> Answer) async throws -> Answer {
        for attempt in 0 ..< times {
            do {
                return try await ask()
            } catch RuntimeError.rejected(Int32(KODOSI_FFI_BUSY)), RuntimeError.unavailable {
                try await Task.sleep(for: .milliseconds(5 << attempt))
            }
        }
        return try await ask()
    }
}

/// Stays until the task that waits here is cancelled, such as the one of a view that leaves.
public nonisolated(nonsending) func untilCancelled() async {
    try? await Task.sleep(for: .seconds(1 << 32))
}

/// Waits until this holds of what the app observes, at most so long.
@MainActor
public func waitUntil(atMost limit: Duration, _ holds: @escaping @MainActor @Sendable () -> Bool) async {
    let changes = Observations { holds() }
    await withTaskGroup(of: Void.self) { group in
        group.addTask { for await done in changes where done { return } }
        group.addTask { try? await Task.sleep(for: limit) }
        _ = await group.next()
        group.cancelAll()
    }
}
