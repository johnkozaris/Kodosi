import Foundation

public enum ProjectTaskChange: String, Sendable {
    case claim
    case release
    case close
    case reopen
}

enum ProjectAction {
    static func post(_ text: String) -> [String: JSONValue] {
        ["type": .string("post"), "text": .string(text)]
    }

    static func deleteMessage(_ messageId: String) -> [String: JSONValue] {
        ["type": .string("deleteMessage"), "messageId": .string(messageId)]
    }

    static let clearConversation: [String: JSONValue] = ["type": .string("clearConversation")]

    static func read(before: UInt64? = nil) -> [String: JSONValue] {
        var action: [String: JSONValue] = ["type": .string("read")]
        if let before {
            action["before"] = .uint(before)
        }
        return action
    }

    static func createTask(_ draft: ProjectTaskDraft) -> [String: JSONValue] {
        var action: [String: JSONValue] = [
            "type": .string("createTask"),
            "title": .string(draft.title.trimmingCharacters(in: .whitespacesAndNewlines)),
            "description": .string(draft.description.trimmingCharacters(in: .whitespacesAndNewlines)),
            "repositoryIds": .array(draft.repositoryIds.sorted().map(JSONValue.string)),
        ]
        if let issueRepositoryId = draft.issueRepositoryId {
            action["issueRepositoryId"] = .string(issueRepositoryId)
        }
        return action
    }

    static func createTask(from message: ProjectMessage) -> [String: JSONValue] {
        let line = message.text.split(whereSeparator: \.isNewline)
            .lazy.map { $0.trimmingCharacters(in: .whitespaces) }
            .first { !$0.isEmpty } ?? message.text
        let author = message.agent ?? message.authorName
        var draft = ProjectTaskDraft()
        draft.title = ProductInput.clip(String(line.prefix(120)), bytes: 256)
        draft.description = ProductInput.clip(String(localized: "From \(author): \(message.text)", bundle: .module), bytes: 16384)
        return createTask(draft)
    }

    static func updateTask(_ taskId: String, change: ProjectTaskChange, note: String? = nil) -> [String: JSONValue] {
        var action: [String: JSONValue] = ["type": .string("updateTask"), "taskId": .string(taskId), "change": .string(change.rawValue)]
        if let note = note?.trimmingCharacters(in: .whitespacesAndNewlines), !note.isEmpty {
            action["note"] = .string(note)
        }
        return action
    }

    static func addRepository(_ address: String) -> [String: JSONValue] {
        ["type": .string("addRepository"), "url": .string(address.trimmingCharacters(in: .whitespacesAndNewlines))]
    }

    static func issues(_ repositoryId: String) -> [String: JSONValue] {
        ["type": .string("issues"), "repositoryId": .string(repositoryId)]
    }

    static func importIssue(repositoryId: String, number: UInt64) -> [String: JSONValue] {
        ["type": .string("importIssue"), "repositoryId": .string(repositoryId), "number": .uint(number)]
    }
}
