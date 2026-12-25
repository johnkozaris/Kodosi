import Foundation

public enum ChatFrame: Decodable, Sendable {
    case snapshot(ChatSnapshot)
    case update(ChatUpdate)
    case answerRejected(String)
    case draft(ChatDraft)

    private enum Key: String, CodingKey {
        case snapshot, update, answerRejected, draft
    }

    public init(from decoder: any Decoder) throws {
        let fields = try decoder.container(keyedBy: Key.self)
        if let snapshot: ChatSnapshot = try fields.ifPresent(.snapshot) {
            self = .snapshot(snapshot)
        } else if let update: ChatUpdate = try fields.ifPresent(.update) {
            self = .update(update)
        } else if let id: String = try fields.ifPresent(.answerRejected) {
            self = .answerRejected(id)
        } else if let draft: ChatDraft = try fields.ifPresent(.draft) {
            self = .draft(draft)
        } else {
            throw DecodingError.dataCorrupted(DecodingError.Context(codingPath: decoder.codingPath, debugDescription: "Unknown chat frame"))
        }
    }
}

/// The unsent message that this device keeps for the conversation that the next frame names.
public struct ChatDraft: Decodable, Sendable {
    let key: String
    let draft: MessageWords
}

public struct ChatSnapshot: Decodable, Equatable, Sendable {
    public let destination: String
    public let revision: UInt64
    public let state: ChatState
    public let now: ChatNow?
    public let facts: ChatFacts
    public let items: [ChatItem]
    @OrEmpty public private(set) var rows: [ChatRowPlan]
    @OrEmpty public private(set) var asks: [ChatAsk]
    @OrEmpty public private(set) var queued: [ChatQueued]
    @OrEmpty public private(set) var tasks: [ChatTask]
    @OrEmpty public private(set) var helpers: [ChatHelper]
    @OrEmpty public private(set) var commands: [ChatCommand]
    @OrEmpty public private(set) var settings: [ChatSetting]
    @OrEmpty public private(set) var peers: [ChatPeer]
}

public struct ChatUpdate: Decodable, Equatable, Sendable {
    public let revision: UInt64
    public let changes: [ChatChange]
    let outline: ChatOutline?
}

struct ChatOutline: Decodable, Equatable, Sendable {
    let from: Int
    let rows: [ChatRowPlan]
}

public struct ChatSpan: Decodable, Equatable, Sendable {
    public let start: Int
    public let end: Int
}

public struct ChatEnd: Decodable, Equatable, Sendable {
    public let how: TurnEnd
    public let ms: UInt64
    public let separate: Bool
}

public struct ChatTrail: Decodable, Equatable, Sendable {
    public let steps: Int
    public let decisions: Int
    public let helpers: Int
    public let failed: Int
    public let asking: Bool
    public let ms: UInt64
    public let batches: [ChatSpan]
}

public struct ChatRowPlan: Decodable, Equatable, Sendable {
    public let item: Int
    public let rest: [ChatSpan]?
    public let live: Bool?
    public let work: ChatTrail?
    public let end: ChatEnd?
}

public struct ChatClip: Decodable, Equatable, Sendable {
    public let head: Int
    public let tail: Int
    public let separator: String
}

public enum ChatChange: Decodable, Equatable, Sendable {
    case insert(index: Int, items: [ChatItem])
    case item(ChatItem)
    case text(id: String, text: String)
    case toolText(id: String, text: String, clip: ChatClip?)
    case remove(id: String)
    case asks([ChatAsk])
    case queued([ChatQueued])
    case tasks([ChatTask])
    case helpers([ChatHelper])
    case commands([ChatCommand])
    case settings([ChatSetting])
    case peers([ChatPeer])
    case facts(ChatFacts)
    case state(ChatState, now: ChatNow?)
    case reset(destination: String)

    private enum Key: String, CodingKey {
        case change, destination, index, items, item, id, text, clip, asks, queued, tasks, helpers, commands, settings, peers, facts, state, now
    }

    public init(from decoder: any Decoder) throws {
        let fields = try decoder.container(keyedBy: Key.self)
        switch try fields.decode(String.self, forKey: .change) {
        case "insert": self = try .insert(index: fields(.index), items: fields(.items))
        case "item": self = try .item(fields(.item))
        case "text": self = try .text(id: fields(.id), text: fields(.text))
        case "toolText": self = try .toolText(id: fields(.id), text: fields(.text), clip: fields.ifPresent(.clip))
        case "remove": self = try .remove(id: fields(.id))
        case "asks": self = try .asks(fields(.asks))
        case "queued": self = try .queued(fields(.queued))
        case "tasks": self = try .tasks(fields(.tasks))
        case "helpers": self = try .helpers(fields(.helpers))
        case "commands": self = try .commands(fields(.commands))
        case "settings": self = try .settings(fields(.settings))
        case "peers": self = try .peers(fields(.peers))
        case "facts": self = try .facts(fields(.facts))
        case "state": self = try .state(fields(.state), now: fields.ifPresent(.now))
        case "reset": self = try .reset(destination: fields(.destination))
        case let change:
            throw DecodingError.dataCorruptedError(forKey: .change, in: fields, debugDescription: "Unknown chat change \(change)")
        }
    }
}

public enum ChatState: String, Decodable, Sendable {
    case away
    case idle
    case working
    case asking
}
