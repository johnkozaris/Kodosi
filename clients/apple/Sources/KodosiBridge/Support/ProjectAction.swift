import Foundation

public enum ProjectTaskChange: String, Sendable {
    case claim
    case release
    case close
    case reopen
}

enum ProjectAction {
    static func post(_ text: String) -> JSONValue {
        ["type": "post", "text": .string(text)]
    }

    static func read(before: UInt64? = nil) -> JSONValue {
        ["type": "read", "before": before.map(JSONValue.uint)]
    }

    static func createTask(_ draft: ProjectTaskDraft) -> JSONValue {
        [
            "type": "createTask", "title": .string(draft.title.trimmingCharacters(in: .whitespacesAndNewlines)),
            "description": .string(draft.description.trimmingCharacters(in: .whitespacesAndNewlines)),
            "repositoryIds": .strings(draft.repositoryIds.sorted()), "issueRepositoryId": draft.issueRepositoryId.map(JSONValue.string),
        ]
    }

    static func createTask(from message: ProjectMessage) -> JSONValue {
        let line = message.text.split(whereSeparator: \.isNewline)
            .lazy.map { $0.trimmingCharacters(in: .whitespaces) }
            .first { !$0.isEmpty } ?? message.text
        let author = message.agent ?? message.authorName
        var draft = ProjectTaskDraft()
        draft.title = ProductInput.clip(String(line.prefix(120)), bytes: 256)
        draft.description = ProductInput.clip(String(localized: "From \(author): \(message.text)", bundle: .module), bytes: 16384)
        return createTask(draft)
    }

    static func updateTask(_ taskId: String, change: ProjectTaskChange, note: String? = nil) -> JSONValue {
        let note = note?.trimmingCharacters(in: .whitespacesAndNewlines) ?? ""
        return [
            "type": "updateTask", "taskId": .string(taskId), "change": .string(change.rawValue), "note": note.isEmpty ? nil : .string(note),
        ]
    }
}
