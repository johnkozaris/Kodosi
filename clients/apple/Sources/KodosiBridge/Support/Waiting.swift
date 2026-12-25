import Observation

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
