import Foundation

/// What the apps ask about a session that they show. It has to be the same run and the same people as on the screen.
public extension CommandSink {
    func mutate(
        _ operation: String, session target: RuntimeSession, current: RuntimeSession?, fields: JSONValue = [:],
    ) async throws {
        guard let current, current.incarnationId == target.incarnationId else {
            throw RuntimeError.sessionChanged
        }
        try await mutate(operation, validated: current, fields: fields)
    }

    internal func share(_ operation: String, expected: SessionAudience, current: RuntimeSession?, fields: JSONValue) async throws {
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

    func paste(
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
}
