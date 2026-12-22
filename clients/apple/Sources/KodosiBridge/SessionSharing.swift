import Foundation

/// A review is bound to the session and everyone with access, independent of list order or presence.
public struct SessionAudience: Equatable, Sendable {
    public let id: String
    public let incarnationId: String
    public let projectId: String?
    public let people: Set<String>
    private let owner: String?
    private let host: String?
    private let isOwner: Bool

    fileprivate init(_ session: RuntimeSession) {
        id = session.id
        incarnationId = session.incarnationId
        projectId = session.projectId
        people = Set(session.sharedWith)
        owner = session.ownerUserId
        host = session.hostDeviceId
        isOwner = session.isOwner
    }
}

public extension RuntimeSession {
    var audience: SessionAudience { SessionAudience(self) }
}

public extension RuntimeError {
    static var sessionChanged: RuntimeError {
        .operation(String(localized: "This session changed. Try again.", bundle: .module))
    }
}

public extension ProjectStore {
    func attach(_ expected: SessionAudience, to projectId: String?, current: RuntimeSession?) async throws {
        if let projectId, project(projectId) == nil { throw RuntimeError.unavailable }
        try await commands.share("session.attachProject", expected: expected, current: current, fields: [
            "projectId": projectId.map(JSONValue.string) ?? .null,
            "expectedProjectId": expected.projectId.map(JSONValue.string) ?? .null,
        ])
    }
}
