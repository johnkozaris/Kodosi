import SwiftUI

/// The caret of a message, and the person or session that is looked for after an `@` in front of it.
public struct MentionSearch {
    #if os(macOS)
        /// In UTF-16, as the editor counts. Nil while words are selected.
        var caret: Int?
        private(set) var caretRequest: (utf16: Int, token: Int)?
    #else
        var selection: TextSelection?
        private var wanted: String.Index?
    #endif
    private var dismissed: String?
    private var highlighted = 0

    public init() {}

    private func index(in text: String) -> String.Index? {
        #if os(macOS)
            caret.flatMap { ProjectMentions.index(utf16Offset: $0, in: text) } ?? text.endIndex
        #else
            Self.caret(in: text, selection: selection)
        #endif
    }

    func query(in text: String, focused: Bool) -> String? {
        guard focused, let caret = index(in: text), let query = ProjectMentions.query(in: text, upTo: caret), query != dismissed else { return nil }
        return query
    }

    public func found(in text: String, focused: Bool, targets: @autoclosure () -> [ProjectMention]) -> [ProjectMention] {
        query(in: text, focused: focused).map { ProjectMentions.suggestions(for: $0, in: targets()) } ?? []
    }

    public func current(in found: [ProjectMention]) -> ProjectMention? {
        found.isEmpty ? nil : found[min(highlighted, found.count - 1)]
    }

    public mutating func pick(_ target: ProjectMention, in text: inout String) {
        guard let caret = index(in: text) else { return }
        let picked = ProjectMentions.completion(in: text, at: caret, with: target)
        text = picked.text
        let end = text.index(text.startIndex, offsetBy: picked.offset)
        moveCaret(to: end, in: text)
        // The name that was written would be found again.
        dismissed = ProjectMentions.query(in: text, upTo: end)
        highlighted = 0
    }

    /// Writes the `@` for the person.
    public mutating func start(in text: inout String) {
        dismissed = nil
        let caret = index(in: text) ?? text.endIndex
        guard ProjectMentions.query(in: text, upTo: caret) == nil else { return }
        let sign = text[..<caret].last.map { $0 == " " || $0.isNewline } ?? true ? "@" : " @"
        let end = text.distance(from: text.startIndex, to: caret) + sign.count
        text.insert(contentsOf: sign, at: caret)
        moveCaret(to: text.index(text.startIndex, offsetBy: end), in: text)
    }

    /// Takes out the `@` and what was typed after it.
    mutating func remove(from text: inout String) {
        guard let caret = index(in: text), let query = ProjectMentions.query(in: text, upTo: caret) else { return }
        text.removeSubrange(text.index(caret, offsetBy: -query.count - 1) ..< caret)
    }

    mutating func moveCaret(to index: String.Index, in text: String) {
        #if os(macOS)
            let place = text.utf16.distance(from: text.startIndex, to: index)
            caret = place
            caretRequest = (place, (caretRequest?.token ?? 0) + 1)
        #else
            selection = TextSelection(insertionPoint: index)
            wanted = index
        #endif
    }

    #if !os(macOS)
        /// The system reports a caret behind the first letter when a box gets the keyboard and no finger tapped a place.
        mutating func focusChanged(asked: Bool, in text: String) {
            if asked { moveCaret(to: wanted.flatMap { Self.safeIndex($0, in: text) } ?? text.endIndex, in: text) }
            wanted = nil
        }
    #endif

    /// The message went out.
    public mutating func reset() {
        #if !os(macOS)
            selection = nil
            wanted = nil
        #endif
        dismissed = nil
        highlighted = 0
    }

    mutating func move(by offset: Int, in found: [ProjectMention]) -> Bool {
        guard !found.isEmpty else { return false }
        highlighted = (min(highlighted, found.count - 1) + offset + found.count) % found.count
        return true
    }

    mutating func dismiss(in text: String, focused: Bool) -> Bool {
        guard let query = query(in: text, focused: focused) else { return false }
        dismissed = query
        return true
    }

    mutating func queryChanged() {
        highlighted = 0
    }

    #if !os(macOS)
        mutating func breakLine(in text: inout String) {
            let range = Self.bounds(in: text, selection: selection)
            let offset = text.distance(from: text.startIndex, to: range.lowerBound)
            text.replaceSubrange(range, with: "\n")
            moveCaret(to: text.index(text.startIndex, offsetBy: offset + 1), in: text)
        }

        private static func bounds(in text: String, selection: TextSelection?) -> Range<String.Index> {
            guard let selection,
                  case let .selection(range) = selection.indices,
                  let lower = safeIndex(range.lowerBound, in: text),
                  let upper = safeIndex(range.upperBound, in: text),
                  lower <= upper
            else { return text.endIndex ..< text.endIndex }
            return lower ..< upper
        }
    #endif

    static func caret(in text: String, selection: TextSelection?) -> String.Index? {
        guard let selection else { return text.endIndex }
        guard case let .selection(range) = selection.indices, range.isEmpty else { return nil }
        return safeIndex(range.lowerBound, in: text)
    }

    private static func safeIndex(_ index: String.Index, in text: String) -> String.Index? {
        guard !text.isEmpty else { return index == text.startIndex ? text.startIndex : nil }
        var utf8 = text
        utf8.makeContiguousUTF8()
        guard index >= utf8.startIndex, index <= utf8.endIndex else { return nil }
        let utf16Cap = utf8.utf8.index(utf8.startIndex, offsetBy: utf8.utf16.count)
        if index > utf16Cap, String(describing: index).contains("utf16") {
            return nil
        }
        guard let pos = index.samePosition(in: utf8) else { return nil }
        let byteOffset = utf8.utf8.distance(from: utf8.startIndex, to: pos)
        guard byteOffset <= text.utf8.count else { return nil }
        let target = text.utf8.index(text.startIndex, offsetBy: byteOffset)
        return String.Index(target, within: text)
    }
}
