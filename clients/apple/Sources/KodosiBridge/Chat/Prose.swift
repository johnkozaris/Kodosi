import Foundation
import KodosiKit

public struct ProseBlock: Equatable, Sendable {
    public enum Body: Equatable, Sendable {
        case text([ProseRun])
        case heading(level: Int, [ProseRun])
        case code(language: String, text: String)
        case table(ProseTable)
        case rule
    }

    public enum Mark: Equatable, Sendable {
        case bullet
        case number(UInt64)
        case done
        case todo
    }

    public let body: Body
    public let lists: [Int]
    public let quote: Int
    public let mark: Mark?

    public init(body: Body, lists: [Int], quote: Int, mark: Mark?) {
        self.body = body
        self.lists = lists
        self.quote = quote
        self.mark = mark
    }

    public static func blocks(of text: String, folder: String? = nil, shown: [String] = []) -> [ProseBlock] {
        let folder = Array((folder ?? "").utf8)
        let shown = Array(shown.joined(separator: "\n").utf8)
        return readProse(text) { words, out, capacity in
            kodosi_prose(
                words.baseAddress, UInt(words.count), folder, UInt(folder.count), shown, UInt(shown.count), out, capacity,
            )
        } ?? []
    }

    public static func written(_ text: String, from: Int, folder: String?, shown: [String], drawn: Int) -> ProseWritten {
        let folder = Array((folder ?? "").utf8)
        let shown = Array(shown.joined(separator: "\n").utf8)
        return readProse(text, from: from) { words, out, capacity in
            kodosi_prose_written(
                words.baseAddress, UInt(words.count), folder, UInt(folder.count), shown, UInt(shown.count),
                UInt(drawn), out, capacity,
            )
        } ?? ProseWritten(blocks: [], settled: 0, from: 0, drawn: drawn)
    }
}

/// Borrows the unread bytes for this call and decodes the runtime's answer.
private func readProse<Result: Decodable>(
    _ text: String, from: Int = 0,
    render: (UnsafeBufferPointer<UInt8>, UnsafeMutablePointer<UInt8>?, UInt) -> Int64,
) -> Result? {
    var text = text
    return text.withUTF8 { bytes in
        guard (0 ... bytes.count).contains(from) else { return nil }
        let words = UnsafeBufferPointer(rebasing: bytes[from...])
        let answer = runtimeAnswer(first: max(4096, words.count * 4)) { out, capacity in render(words, out, capacity) }
        return answer.flatMap { try? JSONDecoder().decode(Result.self, from: $0) }
    }
}

public struct ProseWritten: Sendable, Decodable {
    public let blocks: [ProseBlock]
    public let settled: Int
    public let from: Int
    public let drawn: Int
}

public struct ProseRun: Decodable, Equatable, Sendable {
    public let text: String
    @OrEmpty public private(set) var strong = false
    @OrEmpty public private(set) var emphasis = false
    @OrEmpty public private(set) var code = false
    @OrEmpty public private(set) var struck = false
    public private(set) var link: String?
    public private(set) var file: String?
    public private(set) var mention: Int?

    public static func runs(of text: String, names: [[String]] = []) -> [ProseRun] {
        let names = names.isEmpty ? [] : (try? JSONEncoder().encode(names)).map(Array.init) ?? []
        let decoded: [ProseRun]? = readProse(text) { words, out, capacity in
            kodosi_prose_inline(words.baseAddress, UInt(words.count), names, UInt(names.count), out, capacity)
        }
        return decoded ?? [ProseRun(text: text)]
    }
}

public struct ProseTable: Equatable, Sendable {
    public enum Side: String, Sendable, Decodable {
        case start, center, end
    }

    public let sides: [Side]
    public let header: [[ProseRun]]
    public let rows: [[[ProseRun]]]
}

public extension [ProseRun] {
    var plain: String {
        map(\.text).joined()
    }
}

extension ProseBlock: Decodable {
    private enum Key: String, CodingKey {
        case kind, lists, quote, mark, number, level, runs, language, text, sides, header, rows
    }

    public init(from decoder: any Decoder) throws {
        let values = try decoder.container(keyedBy: Key.self)
        lists = try values(.lists)
        quote = try values(.quote)
        mark = switch try values.decodeIfPresent(String.self, forKey: .mark) {
        case "bullet": .bullet
        case "number": try .number(values(.number))
        case "done": .done
        case "todo": .todo
        default: nil
        }
        body = switch try values.decode(String.self, forKey: .kind) {
        case "heading": try .heading(level: values(.level), values(.runs))
        case "code": try .code(language: values(.language), text: values(.text))
        case "table": try .table(ProseTable(sides: values(.sides), header: values(.header), rows: values(.rows)))
        case "rule": .rule
        default: try .text(values(.runs))
        }
    }
}
