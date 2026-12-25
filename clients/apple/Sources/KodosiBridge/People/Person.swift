/// Someone on Kodosi.
public protocol Person: Identifiable {
    var userId: String { get }
    var handle: String { get }
    var displayName: String { get }
}

public extension Person {
    var id: String {
        userId
    }

    var personName: String {
        displayName.isEmpty ? handle : displayName
    }

    var person: PersonEntry {
        PersonEntry(userId: userId, handle: handle, displayName: displayName)
    }
}

public struct PersonEntry: Person, Decodable, Equatable, Sendable {
    public let userId: String
    public let handle: String
    public let displayName: String
}

public struct FriendEntry: Person, Decodable, Equatable, Sendable {
    public enum IdentityState: String, Decodable, Sendable { case fixed, changed }

    public let userId: String
    public let handle: String
    public let displayName: String
    public let verified: Bool
    public let identityState: IdentityState
    public let inviteNeeded: Bool

    public var identityChanged: Bool {
        identityState == .changed
    }

    public var isVerified: Bool {
        verified && !identityChanged
    }
}
