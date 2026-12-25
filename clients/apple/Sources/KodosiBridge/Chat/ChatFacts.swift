import Foundation

public struct ChatFacts: Decodable, Equatable, Sendable {
    public private(set) var agent: String?
    private(set) var draftKey: String?
    public private(set) var model: String?
    /// What a person calls the model, where the list of the agent's models does not have its id.
    public private(set) var modelName: String?
    public private(set) var folder: String?
    public private(set) var effort: String?
    public private(set) var mode: ChatMode?
    public private(set) var context: ChatContext?
    @OrEmpty public private(set) var limits: [UsageLimit] = []
    public private(set) var cost: Double?
    public private(set) var credits: ChatCredits?
    @OrEmpty public private(set) var background: Int = 0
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

public enum ChatMode: String, Decodable, Sendable {
    case ask
    case edits
    case plan
    case auto
    case rules
    case unrestricted
}
