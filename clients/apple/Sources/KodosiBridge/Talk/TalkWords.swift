import Foundation
import KodosiKit

public struct TalkResult: Equatable, Sendable {
    public let words: String
    public let final: Bool
    public let start: Double
    public let end: Double

    public init(words: String, final: Bool, start: Double, end: Double) {
        self.words = words
        self.final = final
        self.start = start
        self.end = end
    }
}

public struct TalkWords: Equatable, Sendable {
    public private(set) var settled = ""
    public private(set) var tentative = ""
    private var keptTentative = false

    init() {}

    public var text: String {
        Self.joined(settled, tentative)
    }

    public var isEmpty: Bool {
        text.allSatisfy(\.isWhitespace)
    }

    var confirmed: Bool {
        !keptTentative && tentative.isEmpty && !isEmpty
    }

    @discardableResult
    mutating func hear(_ result: TalkResult) -> Bool {
        let before = Self.spoken(text)
        // A phrase can begin with the punctuation that ended the one before.
        var words = settled.isEmpty ? String(result.words.drop { $0.isWhitespace || ",.;:!?…、。，．！？".contains($0) }) : result.words
        if result.final {
            if Self.spoken(words).isEmpty {
                if !tentative.isEmpty { keptTentative = true }
                words = tentative
            }
            settled = Self.joined(settled, words)
            tentative = ""
        } else {
            tentative = words
        }
        return Self.spoken(text) != before
    }

    private static func spoken(_ text: String) -> String {
        String(text.lowercased().filter { $0.isLetter || $0.isNumber })
    }

    /// Two pieces of text as one, with a space between them where their writing has one.
    public static func joined(_ left: String, _ right: String) -> String {
        guard !left.isEmpty, !right.isEmpty else { return left + right }
        let (before, after) = (Array(left.utf8), Array(right.utf8))
        let both = runtimeAnswer(first: before.count + after.count + 1) { out, capacity in
            kodosi_joined_words(before, UInt(before.count), after, UInt(after.count), out, capacity)
        }
        return both.map { String(decoding: $0, as: UTF8.self) } ?? left + right
    }
}
