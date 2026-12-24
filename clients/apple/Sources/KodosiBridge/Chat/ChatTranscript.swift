import Foundation
import Observation

/// The words of an item that is still being written. A view can follow them without the rest of the chat.
@MainActor
@Observable
public final class ChatWriting {
    public private(set) var text: String
    public private(set) var rewritten = 0

    init(_ text: String) {
        self.text = text
    }

    func append(_ more: String) -> String {
        text += more
        return text
    }

    func set(_ text: String) {
        guard self.text != text else { return }
        if !text.hasPrefix(self.text) {
            rewritten += 1
        }
        self.text = text
    }
}

/// What a conversation shows: its items, the rows they stand in, and the words that are still being written.
@MainActor
@Observable
final class ChatTranscript {
    private(set) var isEmpty = true
    @ObservationIgnored private(set) var kept: [ChatItem] = []
    @ObservationIgnored private(set) var rows: [ChatRowPlan] = []
    @ObservationIgnored private var writings: [String: ChatWriting] = [:]

    var items: [ChatItem] {
        access(keyPath: \.items)
        return kept
    }

    func writing(_ item: String) -> ChatWriting? {
        writings[item]
    }

    func show(_ items: [ChatItem], in rows: [ChatRowPlan]) {
        if kept != items || self.rows != rows {
            changing {
                kept = items
                self.rows = rows
            }
        }
        var live: [String: ChatWriting] = [:]
        for item in kept {
            live[item.id] = writing(for: item)
        }
        writings = live
    }

    func clear() {
        show([], in: [])
    }

    /// Puts other rows from one on. False when there are fewer rows than that.
    func outline(from index: Int, _ next: [ChatRowPlan]) -> Bool {
        guard (0 ... rows.count).contains(index) else { return false }
        changing { rows.replaceSubrange(index..., with: next) }
        return true
    }

    /// Takes one change of the items in. False when it does not fit what is here.
    func apply(_ change: ChatChange) -> Bool {
        switch change {
        case let .insert(index, items):
            guard (0 ... kept.count).contains(index) else { return false }
            changing { kept.insert(contentsOf: items, at: index) }
            for item in items {
                writings[item.id] = writing(for: item)
            }
        case let .item(item):
            changing {
                if let index = kept.lastIndex(where: { $0.id == item.id }) {
                    kept[index] = item
                } else {
                    kept.append(item)
                }
            }
            writings[item.id] = writing(for: item)
        case let .text(id, more), let .toolText(id, more, _):
            guard let index = kept.lastIndex(where: { $0.id == id }) else { return false }
            let writing = writings[id]
            let firstWords = writing?.text.isEmpty == true
            let body: ChatBody
            switch (change, kept[index].body) {
            case let (.text, .text(text, live)):
                body = .text(writing?.append(more) ?? text + more, live: live)
            case let (.text, .reasoning(text, live)):
                body = .reasoning(writing?.append(more) ?? text + more, live: live)
            case (.toolText(_, _, let clip), var .tool(tool)):
                switch tool.detail {
                case let .plan(text):
                    tool.detail = .plan(writing?.append(more) ?? text + more)
                case let .command(command, output, background):
                    let words: String
                    if let clip {
                        let units = (output + more).utf16
                        guard clip.head >= 0, clip.tail >= 0, clip.head <= units.count - clip.tail else { return false }
                        words = String(decoding: units.prefix(clip.head), as: UTF16.self) + clip.separator
                            + String(decoding: units.suffix(clip.tail), as: UTF16.self)
                        writing?.set(words)
                    } else {
                        words = writing?.append(more) ?? output + more
                    }
                    tool.detail = .command(command: command, output: words, background: background)
                default: return false
                }
                body = .tool(tool)
            default: return false
            }
            if firstWords || writing == nil {
                changing { kept[index].body = body }
            } else {
                kept[index].body = body
            }
        case let .remove(id):
            changing { kept.removeAll { $0.id == id } }
            writings[id] = nil
        default: return false
        }
        return true
    }

    private func changing(_ change: () -> Void) {
        withMutation(keyPath: \.items, change)
        if isEmpty != kept.isEmpty { isEmpty = kept.isEmpty }
    }

    private func writing(for item: ChatItem) -> ChatWriting? {
        guard let text = item.liveText else { return nil }
        guard let writing = writings[item.id] else { return ChatWriting(text) }
        writing.set(text)
        return writing
    }
}

private extension ChatItem {
    var liveText: String? {
        switch body {
        case let .text(text, true), let .reasoning(text, true): text
        case let .tool(tool): tool.liveText
        default: nil
        }
    }
}
