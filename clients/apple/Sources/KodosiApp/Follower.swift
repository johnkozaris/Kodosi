import Observation

/// Looks at a value, now and after every change of what it reads, and acts when it is another one. It ends with this object.
@MainActor
public final class Follower {
    private let task: Task<Void, Never>

    public init<Value: Equatable & Sendable>(
        _ value: @escaping @MainActor @Sendable () -> Value, act: @escaping @MainActor (Value) -> Void,
    ) {
        task = Task {
            var last: Value?
            for await next in Observations(value) where next != last {
                last = next
                act(next)
            }
        }
    }

    deinit {
        task.cancel()
    }
}
