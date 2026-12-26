import Foundation

public extension [RuntimeSession] {
    func restart(of id: String, owner: String?, host: String?) -> RuntimeSession? {
        first { $0.restoredFrom == id && $0.ownerUserId == owner && $0.hostDeviceId == host }
    }

    func notificationTarget(_ id: String) -> RuntimeSession? {
        let listed = filter { !$0.hidden }
        return listed.first { $0.id == id } ?? listed.first { $0.restoredFrom == id && $0.isOwner }
    }
}

/// The one thing that a step of Dosi names by its ID, the end of its ID, or its name.
public func referred<Item>(_ reference: String, in items: [Item], id: KeyPath<Item, String>, name: KeyPath<Item, String>) -> Item? {
    guard !reference.isEmpty else { return nil }
    let named = items.filter { item in
        item[keyPath: id] == reference || (reference.count >= 4 && item[keyPath: id].hasSuffix(reference))
            || item[keyPath: name].caseInsensitiveCompare(reference) == .orderedSame
    }
    let exact = named.filter { $0[keyPath: id] == reference || $0[keyPath: name] == reference }
    return exact.count == 1 ? exact[0] : named.count == 1 ? named[0] : nil
}

public struct ProgramStatus: Decodable, Equatable, Sendable {
    public let progress: Int?
    public let title: String?
    public let message: String?

    public var caption: String? {
        let text = [title, message].compactMap(\.self).joined(separator: ": ")
        return text.isEmpty ? nil : text
    }
}

public struct TerminalContext: Decodable, Equatable, Sendable {
    public let place: TerminalPlace?
    public let root: Bool
}

public struct BranchChanges: Decodable, Equatable, Sendable {
    public let added: Int
    public let removed: Int

    public var short: String {
        "+\(added) \u{2212}\(removed)"
    }
}

public struct TerminalPlace: Decodable, Equatable, Sendable {
    public enum Kind: String, Decodable, Sendable { case remote, container, vm }

    public let kind: Kind
    public let name: String
}

/// Who came to look at a session last, while this device looked on.
public struct SessionJoin: Decodable, Equatable, Sendable {
    public let userId: String
    private let at: UInt64

    public var date: Date {
        Date(timeIntervalSince1970: TimeInterval(at) / 1000)
    }
}

public enum TerminalLook: String, Decodable, Sendable {
    case dark, light
}

public enum SessionFace: String, Decodable, Hashable, Sendable {
    case terminal, chat
}

/// Why a person cannot use a session as usual.
public struct SessionCondition: Decodable, Equatable, Sendable {
    public let words: String
    /// Something is wrong. Otherwise it is on its way, such as a view that opens.
    public let wrong: Bool
}

/// What a session wants from the person, for the sign beside its name.
public enum SessionSign: String, Decodable, Sendable {
    case hand, question, key, done, failed, changed
}

public struct RuntimeSession: Decodable, Equatable, Identifiable, Sendable {
    public enum Kind: String, Decodable, Sendable { case local, remote }
    public enum Status: String, Decodable, Sendable { case running, reconnecting, offline, closing }
    public enum Connection: String, Decodable, Sendable { case local, connecting, connected, offline, blocked }
    public enum Waiting: String, Decodable, Sendable { case blocked, done, error }

    public let id: String
    public let incarnationId: String
    public let kind: Kind
    public let program: String?
    public let programAccount: Int?
    public let programOutside: Bool?
    public let programNote: String?
    public let programSettings: AgentSettings?
    public let programLive: AgentLive?
    public let programPending: AgentSettings?
    public let programStatus: ProgramStatus?
    public let working: Bool
    public let waiting: Waiting?
    public let activity: String?
    public let context: TerminalContext?
    public let canvas: Canvas?
    /// The window that its agent uses. Only the owner of the session gets it.
    public let window: DesktopState?
    public let face: SessionFace?
    public let shownFace: SessionFace
    public let startingChat: Bool?
    private let helpers: Int?
    private let look: TerminalLook?
    public let name: String
    public let workingDir: String?
    public let repositoryDir: String?
    public let ownerUserId: String?
    public let ownerName: String?
    public let hostDeviceId: String?
    public let hostName: String?
    public let isOwner: Bool
    public let status: Status
    public let connectionState: Connection
    public let showsScreen: Bool?
    public let message: String?
    public let projectId: String?
    public let projectName: String?
    public let connectedUsers: [String]?
    public let joined: SessionJoin?
    public let sharedWith: [String]
    public let restoredFrom: String?
    public let changes: BranchChanges?
    public let attention: Bool
    private let unread: Bool?
    public let sign: SessionSign?
    /// It cannot go on without this person.
    public let needsYou: Bool
    public let hidden: Bool
    private let dosi: Bool?

    // What a person can do with the session and how it reads. The engine works these out.
    public let isConnected: Bool
    public let canOpen: Bool
    public let canControl: Bool
    public let canClose: Bool
    /// Its owner shares it with this person alone. What a project shares goes with the project.
    public let canLeave: Bool
    /// Its agent, or Dosi, takes a question about what is on the canvas.
    public let canAsk: Bool
    /// A person can name it to Dosi: its agent works there, and Dosi reaches it.
    public let canMention: Bool
    public let offersContinue: Bool
    /// Whether there is a chat and a terminal to switch between. A chat that is shown can always be left.
    public let canSwitchFace: Bool
    public let showsChat: Bool
    public let showsChatProgress: Bool
    public let waitsForConnection: Bool
    public let hostOffline: Bool
    /// This device has no connection, so nobody here knows how the session is.
    public let unreachable: Bool
    public let isTroubled: Bool
    /// Only this person uses it, so an agent may work with the windows of its computer.
    public let hasPrivateDesktop: Bool
    public let hostLabel: String
    public let statusLabel: String
    /// What stands under its name in a list, while that matters more than what its agent does.
    public let condition: SessionCondition?
    /// What a person who has it open must know: no connection, its computer is offline, or typed words did not go in.
    public let notice: String?
    /// What stands under its name about its computer and the way there.
    public let hostLine: String?
    public let placeLabel: String?
    public let folderName: String?
    /// What its agent does, when that is worth the first line.
    public let summary: String?

    public var isDosi: Bool {
        dosi == true
    }

    public var repositoryName: String? {
        repositoryDir.flatMap { $0.isEmpty ? nil : HostPath.folderName($0) }
    }

    public var terminalLook: TerminalLook {
        look ?? .dark
    }

    public var workingHelpers: Int {
        helpers ?? 0
    }

    /// What a person writes goes into its chat. Otherwise it goes into its terminal.
    public var chats: Bool {
        face != nil && shownFace == .chat
    }

    public var needsUser: Bool {
        waiting == .blocked
    }

    public var unseen: Bool {
        attention || unread == true
    }

    public var progress: Int? {
        working ? programStatus?.progress : nil
    }

    public var place: TerminalPlace? {
        context?.place
    }

    public var runsAsRoot: Bool {
        context?.root == true
    }

    public var localDirectory: String? {
        kind == .local ? workingDir : nil
    }

    public var otherComputer: String? {
        kind == .local ? nil : hostLabel
    }
}
