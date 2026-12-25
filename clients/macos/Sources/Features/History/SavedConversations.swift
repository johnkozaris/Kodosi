import Foundation
import KodosiBridge
import KodosiDesign

nonisolated enum Provider: String, Decodable, CaseIterable, Sendable {
    case claude, copilot

    var name: String {
        self == .claude ? "Claude" : "Copilot"
    }

    var agent: AgentKind {
        self == .claude ? .claude : .copilot
    }
}

nonisolated struct ProviderConversation: Decodable, Equatable, Identifiable, Sendable {
    let provider: Provider
    let nativeConversationId: String
    let workingDirectory: String
    let title: String?
    /// A session that continues the conversation can be called by its title.
    let titleNames: Bool
    let updatedAt: String?
    var id: String {
        "\(provider.rawValue):\(nativeConversationId)"
    }

    var sessionName: String {
        guard let title, titleNames else { return provider.name }
        return title.trimmingCharacters(in: .whitespacesAndNewlines)
    }

    /// What resumes it in a new session.
    var resume: JSONValue {
        ["provider": .string(provider.rawValue), "nativeConversationId": .string(nativeConversationId)]
    }
}

nonisolated struct ProviderConversationPage: Decodable, Sendable {
    let items: [ProviderConversation]
    let nextCursor: String?
}

nonisolated struct ConversationEntry: Decodable, Equatable, Sendable {
    let role: String
    let content: String
    let toolName: String?
}

nonisolated struct ConversationEntries: Decodable, Sendable {
    let entries: [ConversationEntry]
    let nextBeforeByte: UInt64?
    let sourceFileBytes: UInt64
    let degradedReason: String?
}
