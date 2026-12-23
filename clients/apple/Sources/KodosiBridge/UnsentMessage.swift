import Foundation
import Observation

extension MessageWords {
    var json: JSONValue {
        ["text": .string(text), "literal": .bool(literal), "quote": quote.map(JSONValue.string)]
    }

    /// A slash exposed by an insertion or a receipt is part of the message.
    func withInsertedText(_ words: String) -> Self {
        Self(text: words, literal: words.drop(while: \.isWhitespace).first == "/", quote: quote)
    }

    func appending(_ words: String) -> Self {
        withInsertedText(TalkWords.joined(text, words))
    }
}

/// The message that a person has not sent. The engine keeps it with the conversation that it was written for.
@MainActor
@Observable
final class UnsentMessage {
    private(set) var words = MessageWords()
    private(set) var attachments = DraftAttachments()
    /// Counts the messages that came back into the message box.
    private(set) var restored = 0
    /// The conversation of the message, as soon as the chat knows it.
    @ObservationIgnored private(set) var key: String?
    /// What the engine kept. It comes just before the conversation that it belongs to.
    @ObservationIgnored var kept: ChatDraft?
    /// The id of a message that may have arrived. Sending the same message again takes the same id.
    @ObservationIgnored private var tried: (id: String, attachments: [UUID])?
    @ObservationIgnored var save: (_ words: MessageWords, _ key: String, _ expected: MessageWords?) -> Void = { _, _, _ in }

    func edit(_ next: MessageWords) {
        guard words != next else { return }
        words = next
        tried = nil
        if let key { save(words, key, nil) }
    }

    func id(with attachments: [UUID]) -> String {
        if let tried, tried.attachments == attachments { return tried.id }
        let id = UUIDv7.generate()
        tried = (id, attachments)
        return id
    }

    func notSent() {
        tried = nil
    }

    /// The message arrived. What was written since then stays.
    func sent(_ message: MessageWords) {
        tried = nil
        var next = words
        if next.quote == message.quote { next.quote = nil }
        if !message.text.isEmpty, next.text.hasPrefix(message.text) {
            var remaining = next.text.dropFirst(message.text.count)
            if remaining.first == " ", remaining.dropFirst().first?.isWhitespace != true {
                remaining = remaining.dropFirst()
            }
            next = next.withInsertedText(String(remaining))
        }
        edit(next)
    }

    /// A message of an earlier conversation arrived. That conversation can be open again, with the message in the box.
    func forget(_ message: MessageWords, of key: String?) {
        guard let key else { return }
        save(MessageWords(), key, message)
        if key == self.key, words == message { words = MessageWords() }
    }

    func replaceAttachments() {
        attachments.discard()
        attachments = DraftAttachments()
        tried = nil
    }

    func follow(_ next: String?) {
        guard next != key else { return }
        // What was begun before the chat knew its conversation joins the unsent message of that conversation.
        let begun = key == nil ? words : MessageWords()
        if key != nil { replaceAttachments() }
        key = next
        let kept = kept?.key == next ? kept?.draft ?? MessageWords() : MessageWords()
        self.kept = nil
        var joined = kept.text.isEmpty ? begun : begun.text.isEmpty ? kept : kept.appending(begun.text)
        joined.quote = begun.quote ?? kept.quote
        if words != joined {
            words = joined
            tried = nil
        }
        if let key, joined != kept { save(joined, key, nil) }
        if !kept.text.isEmpty { restored += 1 }
    }
}
