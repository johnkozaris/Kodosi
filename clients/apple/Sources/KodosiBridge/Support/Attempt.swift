import Foundation
import Observation

/// Something that the person asked for on a page. Nothing else starts there while it runs, and what went wrong stands beside it.
@MainActor
@Observable
public final class Attempt {
    /// What it is for, among the rows or choices of the page.
    public private(set) var subject: String?
    public var failure: String?
    /// How often it worked.
    public private(set) var done = 0
    @ObservationIgnored private var task: Task<Void, Never>?

    public init() {}

    public var running: Bool {
        subject != nil
    }

    public func run(_ subject: String = "", _ work: @escaping @MainActor () async throws -> Void) {
        guard !running else { return }
        self.subject = subject
        failure = nil
        task = Task {
            defer { self.subject = nil }
            do {
                try await work()
                done += 1
            } catch {
                if !Task.isCancelled, !RuntimeError.isSilent(error) { failure = error.localizedDescription }
            }
        }
    }

    public func cancel() {
        task?.cancel()
    }
}
