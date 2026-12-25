import Foundation
import KodosiKit
import Synchronization

@MainActor
public final class CommandSink {
    /// Hands a command to the runtime.
    public typealias Transport = @Sendable (_ command: Data) -> Int32?
    /// Hands a whole frame for a pipe to the runtime.
    public typealias FrameTransport = @Sendable (_ frame: Data, _ pipe: String) -> Int32?

    private struct Pending {
        let operation: String
        let complete: (Result<RuntimeEvent, any Error>) -> Void
    }

    typealias Account = (userId: String?, epoch: UInt64)

    private struct Line {
        var transport: Transport?
        var frames: FrameTransport?
        var account: Account = (nil, 0)
    }

    private nonisolated let line = Mutex(Line())
    private var pending: [String: Pending] = [:]
    /// Shows a problem to the person.
    public var onFailure: (String) -> Void = { _ in }

    public init(transport: Transport? = nil) {
        line.withLock { $0.transport = transport }
    }

    public var transport: Transport? {
        get { line.withLock { $0.transport } }
        set { line.withLock { $0.transport = newValue } }
    }

    public var frames: FrameTransport? {
        get { line.withLock { $0.frames } }
        set { line.withLock { $0.frames = newValue } }
    }

    nonisolated var account: Account {
        line.withLock { $0.account }
    }

    public func setAccount(userId: String?, epoch: UInt64) {
        let changed = line.withLock {
            guard $0.account != (userId, epoch) else { return false }
            $0.account = (userId, epoch)
            return true
        }
        if changed {
            // A sign-in changes the account itself, so its answer is still to come.
            cancelPending(RuntimeError.accountChanged) { !$0.hasPrefix("auth.") }
        }
    }

    /// Says what went wrong.
    public func report(_ error: any Error) {
        if !RuntimeError.isSilent(error) { onFailure(error.localizedDescription) }
    }

    /// Does what the person asked for, and says what went wrong.
    public func attempt(_ work: @escaping @MainActor () async throws -> Void) {
        Task {
            do {
                try await work()
            } catch {
                report(error)
            }
        }
    }

    @discardableResult
    public func send(_ type: String, _ fields: JSONValue = [:]) -> Int32? {
        post(type, fields)
    }

    /// Sends nothing when the account is no longer the one that this is for.
    nonisolated func post(_ type: String, _ fields: JSONValue, for account: Account? = nil) -> Int32? {
        let line = line.withLock { $0 }
        if let account, account != line.account {
            return nil
        }
        guard let transport = line.transport else { return nil }
        var command = fields
        command["type"] = .string(type)
        command["requestId"] = fields["requestId"] ?? .string(UUIDv7.generate())
        command["accountUserId"] = line.account.userId.map(JSONValue.string) ?? .null
        command["accountEpoch"] = .uint(line.account.epoch)
        return command.encoded().map(transport) ?? Int32(KODOSI_FFI_DESER_FAILED)
    }

    /// Sends a frame through a pipe, or nothing when the account is no longer the one that the pipe is for.
    nonisolated func post(frame: Data, to pipe: String, for account: Account) -> Int32? {
        let line = line.withLock { $0 }
        return account == line.account ? line.frames?(frame, pipe) : nil
    }

    /// Sends something that has no answer, and throws when the engine does not take it.
    nonisolated func give(_ type: String, _ fields: JSONValue, for account: Account) throws {
        let result = post(type, fields, for: account)
        guard Self.didAcceptSynchronously(result) else { throw result.map(RuntimeError.rejected) ?? RuntimeError.accountChanged }
    }

    /// Asks for something that shows by its events, and says when the runtime refuses it. `ended` runs in any case.
    public func perform(_ type: String, _ fields: JSONValue = [:], ended: @escaping () -> Void = {}) {
        request(type, fields) { [weak self] result in
            ended()
            if case let .failure(error) = result, !RuntimeError.gaveUp(error) { self?.report(error) }
        }
    }

    public func request(_ type: String, _ fields: JSONValue = [:], completion: @escaping (Result<RuntimeEvent, any Error>) -> Void) {
        do {
            try submit(type, fields, answered: completion)
        } catch {
            completion(.failure(error))
        }
    }

    /// Throws when the runtime does not take the command. Its answer comes later.
    public func submit(_ type: String, _ fields: JSONValue, answered: @escaping (Result<RuntimeEvent, any Error>) -> Void) throws {
        let requestId = fields["requestId"]?.stringValue ?? UUIDv7.generate()
        guard pending[requestId] == nil else {
            throw RuntimeError.invalidResponse(String(localized: "That is already in progress.", bundle: .module))
        }
        var fields = fields
        fields["requestId"] = .string(requestId)
        pending[requestId] = Pending(operation: type, complete: answered)
        let result = send(type, fields)
        guard Self.didAcceptSynchronously(result) else {
            pending[requestId] = nil
            throw result.map(RuntimeError.rejected) ?? RuntimeError.unavailable
        }
    }

    public func request(_ type: String, _ fields: JSONValue = [:]) async throws -> RuntimeEvent {
        let requestId = fields["requestId"]?.stringValue ?? UUIDv7.generate()
        var asked = fields
        asked["requestId"] = .string(requestId)
        return try await withTaskCancellationHandler { [asked] in
            try await withCheckedThrowingContinuation { continuation in
                guard !Task.isCancelled else {
                    continuation.resume(throwing: CancellationError())
                    return
                }
                request(type, asked) { continuation.resume(with: $0) }
            }
        } onCancel: {
            Task { @MainActor [weak self] in self?.finish(requestId, result: .failure(CancellationError())) }
        }
    }

    public func mutate(
        _ operation: String, session target: RuntimeSession, current: RuntimeSession?, fields: JSONValue = [:],
    ) async throws {
        guard let current, current.incarnationId == target.incarnationId else {
            throw RuntimeError.sessionChanged
        }
        try await mutate(operation, validated: current, fields: fields)
    }

    func share(_ operation: String, expected: SessionAudience, current: RuntimeSession?, fields: JSONValue) async throws {
        guard let current, current.canOpen, current.isOwner, current.audience == expected else {
            throw RuntimeError.sessionChanged
        }
        var fields = fields
        fields["expectedUserIds"] = .strings(expected.people.sorted())
        try await mutate(operation, validated: current, fields: fields)
    }

    private func mutate(_ operation: String, validated current: RuntimeSession, fields: JSONValue) async throws {
        var fields = fields
        fields["sessionId"] = .string(current.id)
        fields["expectedRuntimeIncarnationId"] = .string(current.incarnationId)
        _ = try await request(operation, fields)
    }

    public func paste(
        into sessionId: String, incarnation: String, text: String = "", pictures: [Data] = [], files: [URL] = [],
        stillCurrent: @MainActor @Sendable () -> Bool = { true },
    ) async throws {
        let owner = account
        @MainActor func paste(_ written: [URL]) async throws {
            guard account == owner else { throw RuntimeError.accountChanged }
            guard stillCurrent() else { throw RuntimeError.unavailable }
            _ = try await request("session.paste", [
                "sessionId": .string(sessionId), "expectedRuntimeIncarnationId": .string(incarnation), "text": .string(text),
                "pictures": .array(written.map { .string($0.path) }), "files": .array(files.map { .string($0.path) }),
            ])
        }
        if pictures.isEmpty {
            try await paste([])
        } else {
            try await AgentPicture.withFiles(pictures, paste)
        }
    }

    /// Gives an answer to the one who asked. The runtime answers every command but the few that go out with `post`.
    public func receive(_ event: RuntimeEvent) {
        guard let requestId = event.requestId, let operation = event.operation, pending[requestId]?.operation == operation else { return }
        switch event.type {
        case "command.done", "command.result": finish(requestId, result: .success(event))
        case "command.error": finish(requestId, result: .failure(RuntimeError(event)))
        default: break
        }
    }

    /// The runtime stops, so no answer comes any more.
    public func endPending() {
        cancelPending(RuntimeError.stopped)
    }

    private func cancelPending(_ error: RuntimeError, where gone: (_ operation: String) -> Bool = { _ in true }) {
        for (requestId, request) in pending where gone(request.operation) {
            finish(requestId, result: .failure(error))
        }
    }

    private func finish(_ requestId: String, result: Result<RuntimeEvent, any Error>) {
        pending.removeValue(forKey: requestId)?.complete(result)
    }

    public nonisolated static func didAcceptSynchronously(_ result: Int32?) -> Bool {
        result == Int32(KODOSI_FFI_OK)
    }
}
