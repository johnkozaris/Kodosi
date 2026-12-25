import Foundation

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

public struct ChatFileChange: Decodable, Equatable, Sendable {
    public let path: String
    public let display: String?
    public let added: Int
    public let removed: Int
    public let lines: [ChangeLine]
}

public struct ChangeLine: Decodable, Equatable, Sendable {
    public let sign: ChangeSign
    public let text: String
}

public enum ChangeSign: String, Decodable, Sendable {
    case same, added, removed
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

public struct ChatStep: Decodable, Equatable, Sendable {
    public let kind: ChatToolKind
    @OrEmpty public private(set) var target: String
}

public struct ChatTask: Decodable, Equatable, Sendable {
    public let text: String
    public let state: TaskState
}

public enum TaskState: String, Decodable, Sendable {
    case pending, working, done
}
