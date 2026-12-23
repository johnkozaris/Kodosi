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

/// What a person wrote for a message. Literal words are no command, although they begin with a slash.
struct MessageWords: Decodable, Equatable {
    var text = ""
    @OrEmpty var literal = false
    var quote: String?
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

public struct ChatTask: Decodable, Equatable, Sendable {
    public let text: String
    public let state: TaskState
}

public enum TaskState: String, Decodable, Sendable {
    case pending, working, done
}

public enum ChatState: String, Decodable, Sendable {
    case away
    case idle
    case working
    case asking
}

public enum ChatNow: Decodable, Equatable, Sendable {
    case thinking
    case waiting
    case retrying
    case writing
    case tool(item: String)
    case compacting

    private enum Key: String, CodingKey {
        case kind, item
    }

    public init(from decoder: any Decoder) throws {
        let fields = try decoder.container(keyedBy: Key.self)
        switch try fields.decode(String.self, forKey: .kind) {
        case "thinking": self = .thinking
        case "waiting": self = .waiting
        case "retrying": self = .retrying
        case "writing": self = .writing
        case "tool": self = try .tool(item: fields(.item))
        case "compacting": self = .compacting
        case let kind:
            throw DecodingError.dataCorruptedError(forKey: .kind, in: fields, debugDescription: "Unknown chat activity \(kind)")
        }
    }
}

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

public enum TurnEnd: String, Decodable, Sendable {
    case done, stopped, failed, refused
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

public struct ChatTool: Decodable, Equatable, Sendable {
    public let name: String
    public let kind: ChatToolKind
    public let state: ChatToolState
    @OrEmpty public private(set) var target: String
    public internal(set) var detail: ChatToolDetail?
    @OrEmpty public private(set) var pictures: [ChatPicture]
    /// What the step says, and what it says of the pictures it worked with.
    @OrEmpty public private(set) var words: String
    public let caption: String?

    public var liveText: String? {
        guard state.isOpen else { return nil }
        switch detail {
        case let .command(_, output, _): return output
        case let .plan(text) where state != .asking: return text
        default: return nil
        }
    }
}

public enum ChatToolKind: String, Decodable, Sendable, CaseIterable {
    case command, read, edit, write, search, web
    case agent
    case skill, question, plan, other
}

public enum ChatToolState: String, Decodable, Sendable {
    case preparing
    case asking
    case running, done, failed, denied, stopped

    public var isOpen: Bool {
        self == .preparing || self == .asking || self == .running
    }
}

public struct ChatFileChange: Decodable, Equatable, Sendable {
    public let path: String
    public let display: String?
    public let added: Int
    public let removed: Int
    public let lines: [ChangeLine]
}

public enum ChatToolDetail: Decodable, Equatable, Sendable {
    case command(command: String, output: String, background: Bool)
    case change(files: [ChatFileChange])
    case output(String)
    case mcp(ChatMCP)
    case question([ChatQuestion], answers: [String])
    case plan(String)
    case agent(name: String, steps: Int, doing: ChatStep?, said: String, children: [ChatChild])

    private enum Key: String, CodingKey {
        case kind, command, output, background, files, text, questions, answers, name, steps, doing, said, children
    }

    public init(from decoder: any Decoder) throws {
        let fields = try decoder.container(keyedBy: Key.self)
        switch try fields.decode(String.self, forKey: .kind) {
        case "command":
            self = try .command(command: fields(.command), output: fields.orEmpty(.output), background: fields.orEmpty(.background))
        case "change": self = try .change(files: fields(.files))
        case "output": self = try .output(fields(.text))
        case "mcp": self = try .mcp(ChatMCP(from: decoder))
        case "question": self = try .question(fields(.questions), answers: fields.orEmpty(.answers))
        case "plan": self = try .plan(fields(.text))
        case "agent":
            self = try .agent(name: fields.orEmpty(.name), steps: fields.orEmpty(.steps), doing: fields.ifPresent(.doing),
                              said: fields.orEmpty(.said), children: fields.orEmpty(.children))
        case let kind:
            throw DecodingError.dataCorruptedError(forKey: .kind, in: fields, debugDescription: "Unknown tool detail \(kind)")
        }
    }
}

public struct ChatMCP: Decodable, Equatable, Sendable {
    public let server: String
    public let tool: String
    public let input: String
    public let output: String
    public let error: String
    public let ms: UInt64?
}

public struct ChatHelper: Identifiable, Decodable, Equatable, Sendable {
    public let id: String
    public let name: String
    public let task: String
    public let steps: Int
    public let doing: ChatStep?
    public let said: String
}

public struct ChatChild: Identifiable, Decodable, Equatable, Sendable {
    public let id: String
    public let name: String
    public let state: ChatToolState
    public let model: String
    public let text: String
}

public struct ChatSource: Decodable, Equatable, Sendable {
    public let label: String
    public let url: String
}

public struct ChatStep: Decodable, Equatable, Sendable {
    public let kind: ChatToolKind
    @OrEmpty public private(set) var target: String
}

public struct ChangeLine: Decodable, Equatable, Sendable {
    public let sign: ChangeSign
    public let text: String
}

public enum ChangeSign: String, Decodable, Sendable {
    case same, added, removed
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

public struct ChatCommand: Decodable, Equatable, Identifiable, Sendable {
    public let name: String
    @OrEmpty public private(set) var description: String
    @OrEmpty public private(set) var origin: String
    @OrEmpty public private(set) var hint: String
    public let opens: ChatControl?
    @OrEmpty public private(set) var terminal: Bool

    public var id: String {
        name
    }
}

public enum ChatControl: String, Decodable, Sendable {
    case model
    case usage
    case settings
}

public struct ChatSetting: Decodable, Equatable, Identifiable, Sendable {
    public let key: String
    public let label: String
    @OrEmpty public private(set) var description: String
    public let kind: ChatSettingKind
    public internal(set) var value: String
    @OrEmpty public private(set) var options: [String]
    @OrEmpty public private(set) var locked: Bool
    public internal(set) var refusal: String?

    public var id: String {
        key
    }
}

public enum ChatSettingKind: String, Decodable, Sendable {
    case toggle, choice, text, number
}

public struct ChatPerson: Decodable, Equatable, Sendable {
    public let id: String
    public let name: String
}

public struct ChatFacts: Decodable, Equatable, Sendable {
    public private(set) var agent: String?
    private(set) var draftKey: String?
    public private(set) var model: String?
    public private(set) var folder: String?
    public private(set) var effort: String?
    public private(set) var mode: ChatMode?
    public private(set) var context: ChatContext?
    @OrEmpty public private(set) var limits: [UsageLimit] = []
    public private(set) var cost: Double?
    public private(set) var credits: ChatCredits?
    @OrEmpty public private(set) var background: Int = 0
}

public struct ChatContext: Decodable, Equatable, Sendable {
    public let tokens: UInt64
    public let window: UInt64
    public let used: Int
    public let level: UsageLevel
}

public struct ChatCredits: Decodable, Equatable, Sendable {
    public let used: Double
    public let limit: Double?
    public let share: Int?
    public let level: UsageLevel
}
