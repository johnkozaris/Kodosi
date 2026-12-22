import Foundation
import KodosiKit
import Synchronization

@MainActor
public final class CommandSink {
    public typealias Transport = @Sendable (Data) -> Int32?

    private struct Pending {
        let operation: String
        let complete: (Result<RuntimeEvent, any Error>) -> Void
    }

    typealias Account = (userId: String?, epoch: UInt64)

    private struct Line {
        var transport: Transport?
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

    /// Says what went wrong, unless the person gave it up themselves or Kodosi asks again by itself.
    public func report(_ error: any Error) {
        switch error {
        case is CancellationError, RuntimeError.declined, RuntimeError.refresh: return
        default: onFailure(error.localizedDescription)
        }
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
    public func send(_ type: String, _ fields: [String: JSONValue] = [:]) -> Int32? {
        send(Self.command(type, fields))
    }

    @discardableResult
    public func send(_ command: some Encodable) -> Int32? {
        do {
            return try post(command)
        } catch {
            report(error)
            return Int32(KODOSI_FFI_DESER_FAILED)
        }
    }

    nonisolated func post(_ type: String, _ fields: [String: JSONValue], for account: Account) -> Int32? {
        do {
            return try post(Self.command(type, fields), for: account)
        } catch {
            return Int32(KODOSI_FFI_DESER_FAILED)
        }
    }

    private nonisolated func post(_ command: some Encodable, for account: Account? = nil) throws -> Int32? {
        let line = line.withLock { $0 }
        if let account, account != line.account {
            return nil
        }
        guard let transport = line.transport else { return nil }
        return try transport(JSONEncoder().encode(RuntimeCommandEnvelope(
            accountUserId: line.account.userId,
            accountEpoch: line.account.epoch,
            command: command,
        )))
    }

    private nonisolated static func command(_ type: String, _ fields: [String: JSONValue]) -> RuntimeCommand {
        var fields = fields
        if fields["requestId"] == nil {
            fields["requestId"] = .string(UUIDv7.generate())
        }
        return RuntimeCommand(type: type, fields: fields)
    }

    /// Asks for something that shows by its events, and says when the runtime refuses it. `ended` runs in any case.
    public func perform(_ type: String, _ fields: [String: JSONValue] = [:], ended: @escaping () -> Void = {}) {
        request(type, fields) { [weak self] result in
            ended()
            if case let .failure(error) = result, !RuntimeError.gaveUp(error) { self?.report(error) }
        }
    }

    public func request(_ type: String, _ fields: [String: JSONValue] = [:], completion: @escaping (Result<RuntimeEvent, any Error>) -> Void) {
        do {
            try submit(type, fields, answered: completion)
        } catch {
            completion(.failure(error))
        }
    }

    /// Throws when the runtime does not take the command. Its answer comes later.
    public func submit(_ type: String, _ fields: [String: JSONValue], answered: @escaping (Result<RuntimeEvent, any Error>) -> Void) throws {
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

    public func request(_ type: String, _ fields: [String: JSONValue] = [:]) async throws -> RuntimeEvent {
        let requestId = fields["requestId"]?.stringValue ?? UUIDv7.generate()
        let fields = fields.merging(["requestId": .string(requestId)]) { given, _ in given }
        return try await withTaskCancellationHandler {
            try await withCheckedThrowingContinuation { continuation in
                guard !Task.isCancelled else {
                    continuation.resume(throwing: CancellationError())
                    return
                }
                request(type, fields) { continuation.resume(with: $0) }
            }
        } onCancel: {
            Task { @MainActor [weak self] in self?.finish(requestId, result: .failure(CancellationError())) }
        }
    }

    public func mutate(
        _ operation: String, session target: RuntimeSession, current: RuntimeSession?, fields: [String: JSONValue] = [:],
    ) async throws {
        guard let current, current.id == target.id, current.incarnationId == target.incarnationId else {
            throw RuntimeError.sessionChanged
        }
        try await mutate(operation, validated: current, fields: fields)
    }

    func share(_ operation: String, expected: SessionAudience, current: RuntimeSession?, fields: [String: JSONValue]) async throws {
        guard let current, current.canOpen, current.isOwner, current.audience == expected else {
            throw RuntimeError.sessionChanged
        }
        var fields = fields
        fields["expectedUserIds"] = .array(expected.people.sorted().map(JSONValue.string))
        try await mutate(operation, validated: current, fields: fields)
    }

    private func mutate(_ operation: String, validated current: RuntimeSession, fields: [String: JSONValue]) async throws {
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
        guard let requestId = event.string("requestId"), let operation = event.string("operation"),
              pending[requestId]?.operation == operation else { return }
        let area = operation.prefix(while: { $0 != "." })
        switch event.type {
        case area + ".result": finish(requestId, result: .success(event))
        case area + ".error": finish(requestId, result: .failure(RuntimeError(event)))
        default: break
        }
    }

    /// The answers that are still to come do not reach this app anymore.
    public func abandonPending() {
        cancelPending(RuntimeError.timedOut)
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

    public func sendTerminalFocus(sessionId: String, clientId: String, subscriptionGeneration: UInt64, requestId: String,
                                  expectedRuntimeIncarnationId: String, returning: Bool = false) -> Int32?
    {
        send(TerminalCommand.focus(sessionId: sessionId, clientId: clientId, subscriptionGeneration: subscriptionGeneration,
                                   requestId: requestId, expectedRuntimeIncarnationId: expectedRuntimeIncarnationId,
                                   returning: returning))
    }

    public func sendTerminalBlur(sessionId: String, clientId: String, subscriptionGeneration: UInt64,
                                 expectedRuntimeIncarnationId: String) -> Int32?
    {
        send(TerminalCommand.blur(sessionId: sessionId, clientId: clientId, subscriptionGeneration: subscriptionGeneration,
                                  requestId: UUIDv7.generate(), expectedRuntimeIncarnationId: expectedRuntimeIncarnationId))
    }

    public func sendTerminalResize(sessionId: String, identity: TerminalResizeIdentity) -> Int32? {
        send(TerminalCommand.resize(sessionId: sessionId, identity: identity))
    }
}
