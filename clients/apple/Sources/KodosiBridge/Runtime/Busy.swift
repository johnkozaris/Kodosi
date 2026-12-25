import KodosiKit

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
