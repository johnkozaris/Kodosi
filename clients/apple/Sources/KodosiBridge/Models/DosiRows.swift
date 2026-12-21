import Foundation
import KodosiKit

/// The runtime needs only item metadata and the identity of a file this device can open.
private struct Entry: Encodable {
    let turn: String
    let computer: String?
    let kind: String
    var live: Bool?
    var empty: Bool?
    var answered: Bool?
    var file: [String]?

    @MainActor init(_ item: DosiItem, store: DosiStore, name: inout String?) {
        turn = item.turn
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
        case let .reasoning(words, writing, _):
            kind = "reasoning"
            live = writing
            empty = words.isEmpty
        case let .tool(tool):
            kind = "tool"
            if tool.action == .show, tool.target?.kind == .file,
               let owner = store.canvas(showing: tool, on: item.computer),
               case let .item(shown)? = owner.canvas?.shown(by: tool, in: owner.workingDir)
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

    public let kind: Kind
    public let start: Int?
    public let items: [Int]
    public private(set) var fileName: String?

    @MainActor static func plan(_ items: [DosiItem], in store: DosiStore) -> [Self] {
        guard !items.isEmpty else { return [] }
        var names: [Int: String] = [:]
        let entries = items.enumerated().map { index, item in
            Entry(item, store: store, name: &names[index])
        }
        guard let input = try? JSONEncoder().encode(entries),
              let output = input.withUnsafeBytes({ bytes in
                  runtimeAnswer(first: max(4096, input.count)) { out, capacity in
                      kodosi_dosi_rows(bytes.bindMemory(to: UInt8.self).baseAddress, UInt(bytes.count), store.busy, out, capacity)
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
