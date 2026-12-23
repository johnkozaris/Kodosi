import Foundation
import Observation
import os

public struct ChatTarget: Equatable {
    fileprivate let chat: ObjectIdentifier
    fileprivate let destination: String
    fileprivate let draftKey: String?
    public let question: ChatAsk?
}

@MainActor
@Observable
public final class SessionChat {
    @Observable
    fileprivate final class Reply {
        enum State { case editing, sent, unconfirmed }

        let ask: ChatAsk
        var state = State.editing
        var text = ""
        /// The words that went out with the answer. Any other words in the field were never sent.
        var submitted = ""
        var picks: [Int: [String]] = [:]

        init(_ ask: ChatAsk) {
            self.ask = ask
        }

        var unsent: String? {
            text == submitted || text.allSatisfy(\.isWhitespace) ? nil : text
        }
    }

    public private(set) var destination = ""
    public private(set) var loaded = false
    public private(set) var state = ChatState.away
    public private(set) var now: ChatNow?
    public private(set) var facts = ChatFacts()
    public private(set) var workingHelpers: [ChatHelper] = []
    public private(set) var queued: [ChatQueued] = []
    public private(set) var tasks: [ChatTask] = []
    public private(set) var commands: [ChatCommand] = []
    public private(set) var settings: [ChatSetting] = []
    public private(set) var peers: [ChatPeer] = []
    public private(set) var linked = false
    public private(set) var failure: String?
    private var replies: [Reply] = []
    private let unsent = UnsentMessage()

    private var reply: Reply? {
        replies.first { $0.state != .sent }
    }

    public var draft: String {
        get {
            guard let reply, reply.ask.body != .terminal else { return unsent.words.text }
            return reply.text
        }
        set {
            guard newValue != draft else { return }
            if let reply, reply.ask.body != .terminal {
                reply.text = newValue
            } else {
                unsent.edit(MessageWords(text: newValue, quote: quote))
            }
        }
    }

    /// Counts the unsent messages that came back into the message box.
    public var draftsRestored: Int { unsent.restored }
    public var literalDraft: Bool { unsent.words.literal }
    public var drafted = 0
    public var quote: String? {
        get { unsent.words.quote }
        set { unsent.edit(MessageWords(text: unsent.words.text, literal: literalDraft, quote: newValue)) }
    }

    public var attachments: DraftAttachments { unsent.attachments }
    private var sendingAttachments: DraftAttachments?
    public var sending: Bool { sendingAttachments != nil }

    @ObservationIgnored private(set) weak var store: ChatStore?
    @ObservationIgnored let session: String
    @ObservationIgnored private(set) var link: DocumentLink?
    @ObservationIgnored private var openTask: Task<Void, Never>?
    @ObservationIgnored private var watchers = 0
    private let transcript = ChatTranscript()
    @ObservationIgnored private var awaitsSnapshot = true
    @ObservationIgnored private var revision: UInt64 = 0
    let pictureLoads = ChatPictureLoads()

    init(store: ChatStore, session: String) {
        self.store = store
        self.session = session
        unsent.save = { [weak self] words, key, expected in
            guard let self else { return }
            self.store?.draftCommands(for: self)?.send("chat.saveDraft", [
                "sessionId": .string(session), "key": .string(key), "draft": words.json, "expected": expected?.json,
            ])
        }
    }

    public var items: [ChatItem] { transcript.items }
    public var isEmpty: Bool { transcript.isEmpty }

    /// The row plan indexes these items. Hidden tiles keep both without observing each revision.
    public func transcript(observing: Bool) -> (rows: [ChatRowPlan], items: [ChatItem]) {
        (transcript.rows, observing ? transcript.items : transcript.kept)
    }

    public func writing(_ item: String) -> ChatWriting? {
        transcript.writing(item)
    }

    public func item(_ id: String) -> ChatItem? {
        items.last { $0.id == id }
    }

    public func control(of draft: String) -> ChatControl? {
        guard question == nil, quote == nil, attachments.isEmpty, !literalDraft else { return nil }
        let text = draft.trimmingCharacters(in: .whitespacesAndNewlines)
        guard text.hasPrefix("/") else { return nil }
        let name = text.dropFirst()
        return commands.first { $0.name == name }?.opens
    }

    public var question: ChatAsk? { reply?.ask }
    public var pendingAnswers: Int { replies.count { $0.state == .sent } }

    public var unconfirmedAnswer: ChatAsk? {
        guard let reply, reply.state == .unconfirmed else { return nil }
        return reply.ask
    }

    public var working: Bool {
        state == .working || state == .asking
    }

    public var canWrite: Bool {
        linked && state != .away
    }

    public var canCompose: Bool {
        canWrite && question?.body != .terminal
    }

    public var replyTarget: ChatTarget? {
        guard canCompose else { return nil }
        return ChatTarget(chat: ObjectIdentifier(self), destination: destination, draftKey: facts.draftKey, question: question)
    }

    private func sameDraft(as target: ChatTarget) -> Bool {
        if let key = target.draftKey { return key == unsent.key }
        return target.destination == destination
    }

    public var canWriteMessage: Bool {
        canWrite && question == nil
    }

    public var messageDestination: String? {
        canWriteMessage && !sending ? destination : nil
    }

    public var canReopen: Bool {
        watchers > 0 && link == nil && openTask == nil
    }

    public func reopenIfNeeded() {
        guard canReopen else { return }
        startOpen()
    }

    public func watch() async {
        attach()
        defer { detach() }
        try? await Task.sleep(nanoseconds: .max)
    }

    private func attach() {
        watchers += 1
        reopenIfNeeded()
    }

    private func detach() {
        watchers -= 1
        if watchers == 0 {
            closeLink()
        }
    }

    private func closeLink() {
        openTask?.cancel()
        openTask = nil
        link?.close()
        link = nil
        awaitsSnapshot = true
        linked = false
    }

    /// SwiftUI can retain the previous tile after it leaves the session list.
    /// Release its history and detach it from the account at removal.
    func retire() {
        store = nil
        closeLink()
        loaded = false
        clearHistory()
        unsent.replaceAttachments()
        replies = []
        queued = []
    }

    func releaseIdleHistory() {
        guard watchers == 0, loaded else { return }
        awaitsSnapshot = true
        loaded = false
        replies.removeAll { $0.state == .editing && $0.text.isEmpty && $0.picks.isEmpty }
        clearHistory()
    }

    private func startOpen() {
        failure = nil
        guard let link = store?.link(of: session) else { return }
        self.link = link
        link.onFrame = { [weak self, weak link] frame in
            MainActor.assumeIsolated {
                guard let link, self?.link === link else { return }
                self?.receive(frame)
            }
        }
        link.onNews = { [weak self, weak link] news in
            MainActor.assumeIsolated { self?.hear(news, on: link) }
        }
        openTask = Task { [weak self] in
            do {
                try await link.open()
                guard let self, self.link === link, !Task.isCancelled else {
                    link.close()
                    return
                }
                openTask = nil
            } catch {
                guard let self, self.link === link else {
                    link.close()
                    return
                }
                openTask = nil
                self.link = nil
                if !Task.isCancelled {
                    failure = error.localizedDescription
                }
            }
        }
    }

    private func hear(_ news: DocumentLink.News, on link: DocumentLink?) {
        guard let link, self.link === link else { return }
        switch news {
        case .open:
            linked = false
            awaitsSnapshot = true
        case let .lost(reason):
            linked = false
            failure = reason
        case .closed:
            closeLink()
            failure = RuntimeError.unavailable.localizedDescription
        }
    }

    @discardableResult
    public func submit() -> Bool {
        let text = draft.trimmingCharacters(in: .whitespacesAndNewlines)
        guard let target = replyTarget, !sending else { return false }
        if let question = target.question {
            return !text.isEmpty && answer(question, .deny(text))
        }
        guard !text.isEmpty || quote != nil || !attachments.isEmpty, attachments.preparing == 0,
              let link else { return false }
        let words = [quote?.quoted, text].compactMap(\.self).filter { !$0.isEmpty }.joined(separator: "\n\n")
        let submitted = unsent.words
        let sentPictures = attachments.pictures
        let sentFiles = attachments.files
        let messageId = unsent.id(with: sentPictures.map(\.id) + sentFiles.map(\.id))
        let literal = literalDraft && words.hasPrefix("/")
        sendingAttachments = attachments
        attachments.holdForSend()
        attach()
        attachments.refusal = nil
        Task { [attachments] in
            defer {
                attachments.finishSend()
                sendingAttachments = nil
                detach()
            }
            do {
                try await link.sendMessage(messageId, words, destination: target.destination, pictures: sentPictures.map(\.data),
                                           files: sentFiles.map(\.url), literal: literal)
                attachments.sent(sentPictures, sentFiles)
                if attachments === self.attachments, sameDraft(as: target) {
                    unsent.sent(submitted)
                } else {
                    unsent.forget(submitted, of: target.draftKey)
                }
            } catch {
                if case RuntimeError.notSent = error { unsent.notSent() }
                attachments.refusal = .said(error.localizedDescription)
            }
        }
        return true
    }

    public func sendStandalone(
        _ words: String,
        promptFor: (agent: String, incarnation: String),
    ) async -> Bool {
        let text = words.trimmingCharacters(in: .whitespacesAndNewlines)
        guard !text.isEmpty else { return false }
        attach()
        defer { detach() }
        if link != nil, !linked || facts.agent == nil {
            await waitUntil(atMost: .seconds(8)) { self.failure != nil || (self.linked && self.facts.agent != nil) }
        }
        guard !Task.isCancelled, facts.agent == promptFor.agent, let destination = messageDestination, let link else { return false }
        do {
            try await link.sendMessage(UUIDv7.generate(), text, destination: destination, pictures: [], files: [], promptFor: promptFor)
            return true
        } catch {
            return false
        }
    }

    public func sendShared(
        _ text: String, attachments: DraftAttachments, to expected: String, stillCurrent: @MainActor @Sendable () -> Bool,
    ) async throws {
        guard messageDestination == expected, let link else { throw RuntimeError.unavailable }
        attach()
        sendingAttachments = attachments
        attachments.holdForSend()
        defer {
            attachments.finishSend()
            sendingAttachments = nil
            detach()
        }
        try await link.sendMessage(UUIDv7.generate(), text, destination: expected, pictures: attachments.pictures.map(\.data),
                                   files: attachments.files.map(\.url), literal: true)
        {
            destination == expected && canWriteMessage && stillCurrent()
        }
    }

    public func write(_ words: String, focus: Bool = true) {
        guard !words.isEmpty else { return }
        unsent.edit(unsent.words.appending(words))
        if focus, question == nil { drafted += 1 }
    }

    public func keepDictation(_ words: String, for target: ChatTarget) {
        guard !words.isEmpty, target.chat == ObjectIdentifier(self), let commands = store?.draftCommands(for: self) else { return }
        if target.question != nil, target == replyTarget {
            draft = TalkWords.joined(draft, words)
        } else if sameDraft(as: target) {
            write(words, focus: false)
        } else if let key = target.draftKey {
            commands.send("chat.appendDraft", ["sessionId": .string(session), "key": .string(key), "text": .string(words)])
        }
    }

    public func picks(for ask: ChatAsk) -> [Int: [String]] {
        replies.first { $0.ask == ask }?.picks ?? [:]
    }

    public func pick(_ values: [String], at index: Int, for ask: ChatAsk) {
        guard let reply, reply.ask == ask, case let .question(fields) = ask.body, fields.indices.contains(index) else { return }
        reply.picks[index] = values
    }

    @discardableResult
    public func answer(_ ask: ChatAsk, _ answer: ChatAnswer) -> Bool {
        guard canCompose, let reply, reply.ask == ask else { return false }
        let sent = request(.answer(ask: ask.id, answer))
        if sent {
            // Only a denial carries the typed words. With any other answer they stay, for the message.
            reply.submitted = if case let .deny(words?) = answer { words } else { "" }
            if !reply.submitted.isEmpty { reply.text = reply.submitted }
        }
        reply.state = sent ? .sent : .unconfirmed
        return sent
    }

    public func unqueue(_ queued: ChatQueued) {
        request(.unqueue(queued.id))
    }

    @discardableResult
    public func handOff(_ peer: ChatPeer) -> Bool {
        canWrite && peers.contains(peer) && request(.handOff(terminal: peer.terminal))
    }

    public func stop() {
        guard working else { return }
        request(.stop)
    }

    public func askSettings() {
        guard canWrite else { return }
        request(.settings)
    }

    public func set(_ setting: ChatSetting, to value: String) {
        guard canWrite, !setting.locked, let index = settings.firstIndex(of: setting),
              request(.set(key: setting.key, value: value)) else { return }
        settings[index].value = value
        settings[index].refusal = nil
    }

    @discardableResult
    private func request(_ request: ChatRequest) -> Bool {
        guard linked, let link,
              let frame = try? JSONEncoder().encode(request.json(destination: destination, revision: revision)) else { return false }
        guard link.send(frame) else {
            linked = false
            awaitsSnapshot = true
            return false
        }
        return true
    }

    func receive(_ frame: Data) {
        let decoded: ChatFrame
        do {
            decoded = try JSONDecoder().decode(ChatFrame.self, from: frame)
        } catch {
            Logger.app.error("A chat frame could not be read: \(error.localizedDescription, privacy: .public)")
            if !awaitsSnapshot {
                renew()
            }
            return
        }
        switch decoded {
        case let .snapshot(snapshot):
            awaitsSnapshot = false
            show(snapshot)
            linked = true
            failure = nil
        case let .draft(draft):
            unsent.kept = draft
        case let .answerRejected(id):
            guard !awaitsSnapshot, let reply = replies.first(where: { $0.ask.id == id }), reply.state == .sent else { return }
            reply.state = .unconfirmed
        case let .update(update):
            guard !awaitsSnapshot, loaded, update.revision > revision else { return }
            guard update.revision == revision + 1 else {
                renew()
                return
            }
            // The draft key and the closing question can arrive in either order in one revision.
            var questions: [ChatAsk]?
            for change in update.changes {
                guard apply(change, questions: &questions) else { return renew() }
            }
            if let questions { updateQuestions(questions) }
            if let outline = update.outline {
                guard transcript.outline(from: outline.from, outline.rows) else { return renew() }
            }
            revision = update.revision
        }
    }

    private func changeDestination(_ next: String) {
        guard destination != next else { return }
        // A provider can rebuild the same conversation. Retire questions against the old draft
        // before following the new key. Never transfer a decision to a replacement question.
        if unsent.key != nil {
            updateQuestions([])
        } else {
            replies.removeAll()
            if !destination.isEmpty { unsent.replaceAttachments() }
        }
        destination = next
        transcript.clear()
    }

    private func updateQuestions(_ next: [ChatAsk], snapshot: Bool = false) {
        for reply in replies where !next.contains(reply.ask) {
            if let words = reply.unsent { write(words, focus: false) }
        }
        replies = next.map { ask in
            guard let kept = replies.first(where: { $0.ask == ask }) else { return Reply(ask) }
            if snapshot, kept.state == .sent { kept.state = .unconfirmed }
            return kept
        }
    }

    private func show(_ snapshot: ChatSnapshot) {
        changeDestination(snapshot.destination)
        unsent.follow(snapshot.facts.draftKey)
        updateQuestions(snapshot.asks, snapshot: true)
        revision = snapshot.revision
        put(\.loaded, true)
        put(\.state, snapshot.state)
        put(\.now, snapshot.now)
        put(\.facts, snapshot.facts)
        transcript.show(snapshot.items, in: snapshot.rows)
        put(\.queued, snapshot.queued)
        put(\.tasks, snapshot.tasks)
        put(\.commands, snapshot.commands)
        put(\.settings, snapshot.settings)
        put(\.peers, snapshot.peers)
        put(\.workingHelpers, snapshot.helpers)
    }

    private func put<Value: Equatable>(_ part: ReferenceWritableKeyPath<SessionChat, Value>, _ value: Value) {
        if self[keyPath: part] != value {
            self[keyPath: part] = value
        }
    }

    /// False when the change does not fit what is here.
    private func apply(_ change: ChatChange, questions: inout [ChatAsk]?) -> Bool {
        switch change {
        case .insert, .item, .text, .toolText, .remove:
            return transcript.apply(change)
        case let .asks(asks):
            questions = asks
        case let .queued(queued):
            put(\.queued, queued)
        case let .tasks(tasks):
            put(\.tasks, tasks)
        case let .helpers(helpers):
            put(\.workingHelpers, helpers)
        case let .commands(commands):
            put(\.commands, commands)
        case let .settings(settings):
            put(\.settings, settings)
        case let .peers(peers):
            put(\.peers, peers)
        case let .facts(facts):
            unsent.follow(facts.draftKey)
            put(\.facts, facts)
        case let .state(state, now):
            put(\.state, state)
            put(\.now, now)
        case let .reset(destination):
            changeDestination(destination)
            questions = nil
            clearHistory()
        }
        return true
    }

    private func clearHistory() {
        transcript.clear()
        put(\.tasks, [])
        put(\.workingHelpers, [])
    }

    private func renew() {
        closeLink()
        reopenIfNeeded()
    }
}

public extension String {
    /// The words as a quote in a message.
    var quoted: String {
        components(separatedBy: .newlines).map { "> " + $0 }.joined(separator: "\n")
    }
}
