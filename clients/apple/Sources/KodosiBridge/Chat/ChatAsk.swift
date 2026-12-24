import Foundation

public struct ChatQuestion: Decodable, Equatable, Sendable {
    public let question: String
    @OrEmpty public private(set) var header: String
    public let options: [ChatOption]
    @OrEmpty public private(set) var multiple: Bool
    @OrEmpty public private(set) var optional: Bool
}

public struct ChatOption: Decodable, Equatable, Sendable {
    public let label: String
    @OrEmpty public private(set) var description: String
}

public struct ChatAsk: Decodable, Equatable, Identifiable, Sendable {
    public let id: String
    public let body: AskBody
}

public enum AskBody: Decodable, Equatable, Sendable {
    case terminal
    case permission(ChatTool, always: AskAlways?, helper: String)
    case question([ChatQuestion])
    case plan(String, choices: [PlanChoice])

    private enum Key: String, CodingKey {
        case kind, tool, always, helper, questions, text, choices
    }

    public init(from decoder: any Decoder) throws {
        let fields = try decoder.container(keyedBy: Key.self)
        switch try fields.decode(String.self, forKey: .kind) {
        case "terminal": self = .terminal
        case "permission":
            self = try .permission(fields(.tool), always: fields.ifPresent(.always),
                                   helper: fields.orEmpty(.helper))
        case "question": self = try .question(fields(.questions))
        case "plan": self = try .plan(fields(.text),
                                      choices: fields(.choices))
        case let kind:
            throw DecodingError.dataCorruptedError(forKey: .kind, in: fields, debugDescription: "Unknown question \(kind)")
        }
    }
}

public enum PlanChoice: String, Decodable, Sendable {
    case go
    case ask
    case edits
    case auto
    case alone
    case helpers
    case leave
}

public struct AskAlways: Decodable, Equatable, Sendable {
    public enum Target: Equatable, Sendable {
        case rule(String)
        case mode(ChatMode)
    }

    public let target: Target
    public let session: Bool

    private enum Key: String, CodingKey {
        case kind, text, mode, session
    }

    public init(from decoder: any Decoder) throws {
        let fields = try decoder.container(keyedBy: Key.self)
        session = try fields(.session)
        switch try fields.decode(String.self, forKey: .kind) {
        case "rule": target = try .rule(fields(.text))
        case "mode": target = try .mode(fields(.mode))
        case let kind:
            throw DecodingError.dataCorruptedError(forKey: .kind, in: fields, debugDescription: "Unknown offer \(kind)")
        }
    }
}

public enum ChatMode: String, Decodable, Sendable {
    case ask
    case edits
    case plan
    case auto
    case rules
    case unrestricted
}

public enum ChatRequest: Equatable, Sendable {
    case handOff(terminal: String)
    case unqueue(String)
    case answer(ask: String, ChatAnswer)
    case stop
    case settings
    case set(key: String, value: String)

    func json(destination: String, revision: UInt64) -> JSONValue {
        switch self {
        case let .handOff(terminal):
            ["do": "handOff", "destination": .string(destination), "terminal": .string(terminal)]
        case let .unqueue(id): ["do": "unqueue", "id": .string(id)]
        case let .answer(ask, answer): ["do": "answer", "ask": .string(ask), "answer": answer.json]
        case .stop: ["do": "stop", "destination": .string(destination), "revision": .uint(revision)]
        case .settings: ["do": "settings", "destination": .string(destination)]
        case let .set(key, value):
            ["do": "set", "destination": .string(destination), "key": .string(key), "value": .string(value)]
        }
    }
}

public enum ChatAnswer: Equatable, Sendable {
    case allow
    case always
    case deny(String?)
    case answers([[String]])
    case plan(PlanChoice)

    var json: JSONValue {
        switch self {
        case .allow: ["kind": "allow"]
        case .always: ["kind": "always"]
        case let .deny(text?): ["kind": "deny", "text": .string(text)]
        case .deny(nil): ["kind": "deny"]
        case let .answers(answers): ["kind": "answers", "answers": .array(answers.map { .array($0.map(JSONValue.string)) })]
        case let .plan(choice): ["kind": "plan", "choice": .string(choice.rawValue)]
        }
    }
}
