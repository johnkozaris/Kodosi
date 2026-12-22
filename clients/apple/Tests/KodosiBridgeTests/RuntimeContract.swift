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
