import Foundation
import KodosiKit

private struct Outline: Encodable {
    /// The turn that runs.
    let turn: String?
    let items: [Entry]
}

/// The runtime needs only item metadata and the identity of a file this device can open.
private struct Entry: Encodable {
    let turn: String
    let at: Int64
    let computer: String?
    let kind: String
    var live: Bool?
    var empty: Bool?
    var answered: Bool?
    var seconds: Int?
    var status: String?
    var action: String?
    var target: [String]?
    var file: [String]?

    @MainActor init(_ item: DosiItem, store: DosiStore, name: inout String?) {
        turn = item.turn
        at = item.at
        computer = item.computer
        switch item.body {
        case .person: kind = "person"
        case .notice: kind = "notice"
        case let .question(question):
            kind = "question"
            answered = !question.open
        case let .text(words, writing):
            kind = "text"
            live = writing
            empty = words.isEmpty
        case let .reasoning(words, writing, duration):
            kind = "reasoning"
            seconds = duration
            live = writing
            empty = words.isEmpty
        case let .tool(tool):
            kind = "tool"
            status = tool.status.rawValue
            action = tool.action.rawValue
            target = tool.target.map { [$0.kind.rawValue, $0.value] }
            if tool.action == .show, tool.target?.kind == .file,
               case let (owner, .item(shown))? = store.canvas(showing: tool, on: item.computer)
            {
                file = [owner.id, shown.key]
                name = shown.name
            }
        }
    }
}

public struct DosiRowPlan: Decodable, Sendable {
    public enum Kind: String, Decodable, Sendable {
        case item, work, file, footer
    }

    public struct Work: Decodable, Equatable, Sendable {
        public let failed: Int
        public let running: Bool
        public let summary: String?
        public let seconds: Int
        public let marks: [Int]
        public let touched: [Int]
        public let edits: [Int]
    }

    public let kind: Kind
    public let work: Work?
    public let start: Int?
    public let items: [Int]
    public private(set) var fileName: String?

    @MainActor static func plan(_ items: [DosiItem], in store: DosiStore) -> [Self] {
        guard !items.isEmpty else { return [] }
        var names: [Int: String] = [:]
        let entries = items.enumerated().map { index, item in
            Entry(item, store: store, name: &names[index])
        }
        guard let input = try? JSONEncoder().encode(Outline(turn: store.status.turn, items: entries)),
              let output = input.withUnsafeBytes({ bytes in
                  runtimeAnswer(first: max(4096, input.count)) { out, capacity in
                      kodosi_dosi_rows(bytes.bindMemory(to: UInt8.self).baseAddress, UInt(bytes.count), out, capacity)
                  }
              }),
              var rows = try? JSONDecoder().decode([Self].self, from: output)
        else { return [] }
        for index in rows.indices where rows[index].kind == .file {
            rows[index].fileName = rows[index].items.first.flatMap { names[$0] }
        }
        return rows
    }
}
