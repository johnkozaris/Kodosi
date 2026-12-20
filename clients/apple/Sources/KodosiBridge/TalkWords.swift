import Foundation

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
        var words = settled.isEmpty ? String(result.words.drop { $0.isWhitespace || $0.closesPhrase }) : result.words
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

    public static func joined(_ left: String, _ right: String) -> String {
        guard let last = left.last else { return right }
        guard let first = right.first else { return left }
        if last.isWhitespace || first.isWhitespace || first.closesPhrase || last.writesWithoutSpaces
            || first.writesWithoutSpaces
        {
            return left + right
        }
        return left + " " + right
    }
}

private extension Character {
    var closesPhrase: Bool {
        guard let category = unicodeScalars.first?.properties.generalCategory else { return false }
        return switch category {
        case .connectorPunctuation, .dashPunctuation, .closePunctuation, .finalPunctuation: true
        case .otherPunctuation: self != "¿" && self != "¡"
        default: false
        }
    }

    var writesWithoutSpaces: Bool {
        guard let scalar = unicodeScalars.first?.value else { return false }
        return switch scalar {
        case 0x3000 ... 0x30FF, 0x31F0 ... 0x31FF, 0x3400 ... 0x4DBF, 0x4E00 ... 0x9FFF, 0xF900 ... 0xFAFF,
             0xFF00 ... 0xFFEF, 0x20000 ... 0x2FA1F: true
        default: false
        }
    }
}
