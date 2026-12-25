import Foundation
import KodosiKit
import Observation

/// Where a person writes words that are not sent yet.
public enum DraftPlace: Equatable, Sendable {
    case chat(session: String, conversation: String)
    /// The message box under the terminal of a session.
    case terminal(session: String)
    case project(String)
    case dosi
    /// The first words of a new session.
    case launcher

    var json: JSONValue {
        switch self {
        case let .chat(session, conversation): ["in": "chat", "sessionId": .string(session), "conversation": .string(conversation)]
        case let .terminal(session): ["in": "terminal", "sessionId": .string(session)]
        case let .project(id): ["in": "project", "projectId": .string(id)]
        case .dosi: ["in": "dosi"]
        case .launcher: ["in": "launcher"]
        }
    }
}

/// What a person wrote for a message. Literal words are no command, although they begin with a slash.
public struct MessageWords: Decodable, Equatable, Sendable {
    var text = ""
    @OrEmpty var literal = false
    var quote: String?

    var json: JSONValue {
        ["text": .string(text), "literal": .bool(literal), "quote": quote.map(JSONValue.string)]
    }
}

/// What a person wrote in one place and has not sent. The engine keeps it there and has the rules for it.
@MainActor
@Observable
public final class UnsentWords {
    /// Tests run without the engine and put their own rule in its place.
    static var rule = runtimeRule(kodosi_draft_step)

    private(set) var words = MessageWords()
    /// Counts the words that came back.
    private(set) var restored = 0
    /// Where the engine keeps them, once what it kept there is here.
    @ObservationIgnored private(set) var place: DraftPlace?
    @ObservationIgnored private var opening: DraftPlace?
    @ObservationIgnored private var lent: MessageWords?
    @ObservationIgnored private let commands: CommandSink

    public init(commands: CommandSink) {
        self.commands = commands
    }

    public var text: String {
        get { words.text }
        set { edit(MessageWords(text: newValue, quote: words.quote)) }
    }

    public var isBlank: Bool {
        text.allSatisfy(\.isWhitespace)
    }

    func edit(_ next: MessageWords) {
        guard words != next else { return }
        words = next
        save()
    }

    /// Adds words from elsewhere, such as dictation.
    public func append(_ text: String) {
        take(["type": "append", "text": .string(text)])
    }

    /// Adds words that stand on a line of their own, such as a question about something on the canvas.
    func line(_ text: String) {
        take(["type": "line", "text": .string(text)])
    }

    /// Adds them where they belong, also when these are the words of another place.
    func append(_ text: String, at place: DraftPlace) {
        if place == self.place {
            append(text)
        } else {
            commands.send("draft.append", ["place": place.json, "text": .string(text)])
        }
    }

    /// This arrived. What was written since then stays.
    func sent(_ message: MessageWords) {
        take(["type": "sent", "draft": message.json])
    }

    public func sent(_ text: String) {
        sent(MessageWords(text: text))
    }

    /// Empties the box for the next message. The engine keeps these words until `settle` says how they went.
    func lend() -> String {
        lent = words
        words = MessageWords()
        return lent?.text ?? ""
    }

    /// They arrived, or they come back and stand above what was written since.
    func settle(arrived: Bool) {
        guard let lent else { return }
        self.lent = nil
        if !arrived { words = step(["type": "returned", "draft": lent.json]) }
        save()
    }

    /// Shows what the engine keeps at a place, and keeps the words there from now on.
    public func open(_ next: DraftPlace) {
        guard place != next, opening != next else { return }
        opening = next
        commands.request("draft.read", ["place": next.json]) { [weak self] answer in
            guard let self, opening == next else { return }
            opening = nil
            if let kept: MessageWords = try? answer.get().value("draft") { move(to: next, kept: kept) }
        }
    }

    /// What was begun before any place was known stands behind the words that the engine kept for the first one.
    func move(to next: DraftPlace?, kept: MessageWords = MessageWords()) {
        guard place != next else { return }
        if place != nil { words = MessageWords() }
        place = next
        words = step(["type": "join", "kept": kept.json])
        if words != kept { save() }
        if !kept.text.isEmpty { restored += 1 }
    }

    /// The app forgets the words, but the engine keeps those that have a place.
    public func forget() {
        (place, opening, lent) = (nil, nil, nil)
        words = MessageWords()
    }

    private func take(_ action: JSONValue) {
        edit(step(action))
    }

    private func step(_ action: JSONValue) -> MessageWords {
        guard let draft = words.json.encoded(), let action = action.encoded(), let next = Self.rule(draft, action),
              let words = try? JSONDecoder().decode(MessageWords.self, from: next) else { return words }
        return words
    }

    private func save() {
        guard let place, lent == nil else { return }
        commands.send("draft.save", ["place": place.json, "draft": words.json])
    }
}
