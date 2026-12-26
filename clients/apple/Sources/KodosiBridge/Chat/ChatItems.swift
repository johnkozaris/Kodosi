import Foundation

public struct ChatItem: Decodable, Equatable, Identifiable, Sendable {
    public let id: String
    public let at: UInt64
    public var body: ChatBody
}

public enum ChatBody: Decodable, Equatable, Sendable {
    case person(ChatSaid, by: ChatPerson?)
    case text(String, live: Bool)
    case reasoning(String, live: Bool)
    case canvasFile(key: String, name: String)
    case sources([ChatSource])
    case tool(ChatTool)
    case pictures([ChatPicture], text: String)
    case turn(TurnEnd, ms: UInt64)
    case note(ChatNote)

    private enum Key: String, CodingKey {
        case kind, text, by, live, tool, pictures, end, ms, note, key, name, sources
    }

    public init(from decoder: any Decoder) throws {
        let fields = try decoder.container(keyedBy: Key.self)
        switch try fields.decode(String.self, forKey: .kind) {
        case "person": self = try .person(ChatSaid(from: decoder), by: fields.ifPresent(.by))
        case "text": self = try .text(fields(.text), live: fields.orEmpty(.live))
        case "reasoning": self = try .reasoning(fields(.text), live: fields.orEmpty(.live))
        case "canvasFile": self = try .canvasFile(key: fields(.key), name: fields(.name))
        case "sources": self = try .sources(fields(.sources))
        case "tool": self = try .tool(fields(.tool))
        case "pictures":
            self = try .pictures(fields(.pictures), text: fields.orEmpty(.text))
        case "turn": self = try .turn(fields(.end), ms: fields.orEmpty(.ms))
        case "note": self = try .note(fields(.note))
        case let kind:
            throw DecodingError.dataCorruptedError(forKey: .kind, in: fields, debugDescription: "Unknown chat item \(kind)")
        }
    }
}

public enum ChatNote: Decodable, Equatable, Sendable {
    case compacted
    case reverted
    case signedOut
    case recap(String)
    case failed(error: String, text: String)

    private enum Key: String, CodingKey {
        case kind, error, text
    }

    public init(from decoder: any Decoder) throws {
        let fields = try decoder.container(keyedBy: Key.self)
        switch try fields.decode(String.self, forKey: .kind) {
        case "compacted": self = .compacted
        case "reverted": self = .reverted
        case "signedOut": self = .signedOut
        case "recap": self = try .recap(fields(.text))
        case "failed":
            self = try .failed(error: fields(.error), text: fields.orEmpty(.text))
        case let kind:
            throw DecodingError.dataCorruptedError(forKey: .kind, in: fields, debugDescription: "Unknown chat note \(kind)")
        }
    }
}

public enum TurnEnd: String, Decodable, Sendable {
    case done, stopped, failed, refused
}

public struct ChatPerson: Decodable, Equatable, Sendable {
    public let id: String
    public let name: String
}

public struct ChatSource: Decodable, Equatable, Sendable {
    public let label: String
    public let url: String
}

public struct ChatQueued: Decodable, Equatable, Identifiable, Sendable {
    public let id: String
    public let said: ChatSaid
    public let refused: String?
    public let terminal: Bool
    public let given: ChatGiven?
    public let starting: Bool
    public let by: ChatPerson?

    private enum Key: String, CodingKey {
        case id, refused, terminal, given, starting, by
    }

    public init(from decoder: any Decoder) throws {
        let fields = try decoder.container(keyedBy: Key.self)
        id = try fields(.id)
        said = try ChatSaid(from: decoder)
        refused = try fields.ifPresent(.refused)
        terminal = try fields.orEmpty(.terminal)
        given = try fields.ifPresent(.given)
        starting = try fields.orEmpty(.starting)
        by = try fields.ifPresent(.by)
    }
}

public enum ChatGiven: String, Decodable, Sendable {
    case step
    case turn
}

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
    public let fromNote: FromNote?
    public let relay: ChatRelay?
    @OrEmpty public private(set) var mentions: [ChatMention]
    public let handoff: ChatMention?
    @OrEmpty public private(set) var pictures: [ChatPicture]
    @OrEmpty public private(set) var files: [ChatFile]
}

/// The note that a person asks about, apart from their words.
public struct FromNote: Decodable, Equatable, Sendable {
    public let name: String
    @OrEmpty public private(set) var text: String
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
