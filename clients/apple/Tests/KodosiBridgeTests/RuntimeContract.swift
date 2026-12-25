import Foundation
import KodosiBridge
import Testing

enum RuntimeContract {
    private struct Shape {
        let required: Set<String>
        let allowed: Set<String>
    }

    private static let shapes: [String: Shape] = load()

    static func verify(_ data: Data, sourceLocation: SourceLocation = #_sourceLocation) {
        if let violation = violation(in: data) {
            Issue.record(Comment(rawValue: violation), sourceLocation: sourceLocation)
        }
    }

    static func violation(in data: Data) -> String? {
        guard let command = try? JSONSerialization.jsonObject(with: data) as? [String: Any],
              let type = command["type"] as? String
        else { return "The app sent something that is not a runtime command." }
        guard let shape = shapes[type] else { return "The runtime has no command \(type)." }
        let keys = Set(command.keys)
        let missing = shape.required.subtracting(keys).sorted()
        let unknown = keys.subtracting(shape.allowed).sorted()
        guard !missing.isEmpty || !unknown.isEmpty else { return nil }
        return "\(type) is missing \(missing) and has unknown fields \(unknown)."
    }

    /// The kinds of events that nobody takes here. Who takes one shows also without what it says, so only those that are
    /// read on the way in say something.
    static func untaken(by receive: (RuntimeEvent) throws -> Void) throws -> Set<String> {
        let fields: [String: Any] = [
            "accountUserId": "user-1", "accountEpoch": 1, "sessions": [], "computers": [], "complete": false, "frame": "",
            "item": ["id": "", "turn": "", "at": 0, "body": ["kind": "person", "text": ""]],
        ]
        let kinds = (schema()["events"] as? [String: Any])?["by type"] as? [String: Any]
        var untaken: Set<String> = []
        for kind in try #require(kinds).keys {
            let event = try RuntimeEvent(JSONSerialization.data(withJSONObject: fields.merging(["type": kind]) { $1 }))
            do { try receive(event) } catch is UntakenEvent { untaken.insert(kind) } catch {}
        }
        return untaken
    }

    private static func schema() -> [String: Any] {
        let url = URL(filePath: #filePath)
            .deletingLastPathComponent()
            .appending(path: "../../../../protocol/desktop-runtime.json")
            .standardizedFileURL
        guard let data = try? Data(contentsOf: url),
              let root = try? JSONSerialization.jsonObject(with: data) as? [String: Any]
        else { return [:] }
        return root
    }

    private static func load() -> [String: Shape] {
        let contract = schema()
        let envelope = contract["everyCommand"] as? [String: Any] ?? [:]
        let commands = (contract["commands"] as? [String: Any])?["by type"] as? [String: [String: Any]]
        return (commands ?? [:]).mapValues { fields in
            let names = ["type"] + fields.keys + envelope.keys
            return Shape(
                required: Set(names.filter { !$0.hasSuffix("?") }),
                allowed: Set(names.map { $0.hasSuffix("?") ? String($0.dropLast()) : $0 }),
            )
        }
    }
}
