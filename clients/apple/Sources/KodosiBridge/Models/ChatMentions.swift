import Foundation

public struct ChatRelay: Decodable, Equatable, Sendable {
    @OrEmpty public private(set) var person: String
    @OrEmpty public private(set) var agent: String
    @OrEmpty public private(set) var agentLabel: String
    @OrEmpty public private(set) var session: String
    public let sessionId: String?
    @OrEmpty public private(set) var project: String
    @OrEmpty public private(set) var count: Int
}

public struct ChatSaid: Decodable, Equatable, Sendable {
    public let text: String
    public let relay: ChatRelay?
    @OrEmpty public private(set) var mentions: [ChatMention]
    public let handoff: ChatMention?
    @OrEmpty public private(set) var pictures: [ChatPicture]
    @OrEmpty public private(set) var files: [ChatFile]
}

public struct ChatFile: Decodable, Equatable, Sendable {
    public let name: String
}

public struct ChatPicture: Decodable, Equatable, Sendable {
    @OrEmpty public private(set) var name: String
    @OrEmpty public private(set) var width: Int
    @OrEmpty public private(set) var height: Int
}

public struct ChatMention: Decodable, Equatable, Sendable {
    public let name: String
    @OrEmpty public private(set) var agent: String
}

public struct ChatPeer: Decodable, Equatable, Identifiable, Sendable {
    public let terminal: String
    public let name: String
    public let agent: String
    @OrEmpty public private(set) var place: String

    public var id: String {
        terminal
    }
}
