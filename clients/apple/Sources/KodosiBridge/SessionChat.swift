import CoreGraphics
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

    private struct Message: Equatable {
        var text = ""
        var literal = false
        var quote: String?

        var stored: JSONValue {
            var fields: [String: JSONValue] = ["text": .string(text), "literal": .bool(literal)]
            if let quote { fields["quote"] = .string(quote) }
            return .object(fields)
        }

        func appending(_ words: String) -> Self {
            let joined = TalkWords.joined(text, words)
            return Self(text: joined, literal: joined.drop(while: \.isWhitespace).first == "/", quote: quote)
        }
    }

    private enum DraftRead {
        case pending(UUID, fallback: String?)
        case failed
    }

    public private(set) var destination = ""
    public private(set) var loaded = false
    public private(set) var state = ChatState.away
    public private(set) var now: ChatNow?
    public private(set) var facts = ChatFacts()
    public private(set) var isEmpty = true
    public private(set) var workingHelpers: [ChatHelper] = []
    public private(set) var queued: [ChatQueued] = []
    public private(set) var tasks: [ChatTask] = []
    public private(set) var commands: [ChatCommand] = []
    public private(set) var settings: [ChatSetting] = []
    public private(set) var peers: [ChatPeer] = []
    public private(set) var linked = false
    public private(set) var failure: String?
    private var replies: [Reply] = []
    @ObservationIgnored private var draftKey: String?
    @ObservationIgnored private var readingDraft: DraftRead?
    public private(set) var draftRestored = false
    private var message = Message()

    private var reply: Reply? {
        replies.first { $0.state != .sent }
    }

    public var draft: String {
        get {
            guard let reply, reply.ask.body != .terminal else { return message.text }
            return reply.text
        }
        set {
            guard newValue != draft else { return }
            if let reply, reply.ask.body != .terminal {
                reply.text = newValue
            } else {
                editMessage(Message(text: newValue, quote: quote))
            }
        }
    }

    public var literalDraft: Bool { message.literal }
    public var drafted = 0
    public var quote: String? {
        get { message.quote }
        set { editMessage(Message(text: message.text, literal: message.literal, quote: newValue)) }
    }

    public private(set) var attachments = DraftAttachments()
    private var sendingAttachments: DraftAttachments?
    public var sending: Bool { sendingAttachments != nil }

    @ObservationIgnored private weak var store: ChatStore?
    @ObservationIgnored let session: String
    @ObservationIgnored private var link: DocumentLink?
    @ObservationIgnored private var openTask: Task<Void, Never>?
    @ObservationIgnored private var watchers = 0
    @ObservationIgnored private var kept: [ChatItem] = []
    @ObservationIgnored private(set) var rows: [ChatRowPlan] = []
    @ObservationIgnored private var writings: [String: ChatWriting] = [:]
    @ObservationIgnored private var awaitsSnapshot = true
    @ObservationIgnored private var revision: UInt64 = 0
    @ObservationIgnored private var draftMessage: (id: String, attachments: [UUID])?
    @ObservationIgnored private let pictureLoads = ChatPictureLoads()

    init(store: ChatStore, session: String) {
        self.store = store
        self.session = session
    }

    public var items: [ChatItem] {
        access(keyPath: \.items)
        return kept
    }

    /// The row plan indexes these items. Hidden tiles keep both without observing each revision.
    public func transcript(observing: Bool) -> (rows: [ChatRowPlan], items: [ChatItem]) {
        (rows, observing ? items : kept)
    }

    public func writing(_ item: String) -> ChatWriting? {
        writings[item]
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
        if let key = target.draftKey { return key == draftKey }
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
        replaceAttachments()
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
        let sentQuote = quote
        let words = if let sentQuote {
            sentQuote.components(separatedBy: .newlines).map { "> " + $0 }.joined(separator: "\n") + (text.isEmpty ? "" : "\n\n" + text)
        } else {
            text
        }
        let submitted = message
        let typed = submitted.text
        let sentPictures = attachments.pictures
        let sentFiles = attachments.files
        let ids = sentPictures.map(\.id) + sentFiles.map(\.id)
        let messageId = draftMessage.flatMap { $0.attachments == ids ? $0.id : nil } ?? UUIDv7.generate()
        let literal = literalDraft && words.hasPrefix("/")
        draftMessage = (messageId, ids)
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
                guard attachments === self.attachments, sameDraft(as: target) else {
                    acknowledge(submitted, for: target.draftKey)
                    return
                }
                draftMessage = nil
                var next = message
                if next.quote == sentQuote { next.quote = nil }
                if !typed.isEmpty, next.text.hasPrefix(typed) {
                    var remaining = next.text.dropFirst(typed.count)
                    if remaining.first == " ", remaining.dropFirst().first?.isWhitespace != true {
                        remaining = remaining.dropFirst()
                    }
                    next.text = String(remaining)
                    next.literal = false
                }
                editMessage(next)
            } catch {
                if case RuntimeError.refused = error { draftMessage = nil }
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
            let ready = Observations { self.failure != nil || (self.linked && self.facts.agent != nil) }
            await withTaskGroup(of: Void.self) { group in
                group.addTask { for await done in ready where done { return } }
                group.addTask { try? await Task.sleep(for: .seconds(8)) }
                _ = await group.next()
                group.cancelAll()
            }
        }
        guard !Task.isCancelled, facts.agent == promptFor.agent, let destination = messageDestination, let link else { return false }
        do {
            try await link.sendMessage(UUIDv7.generate(), text, destination: destination, pictures: [], files: [], promptFor: promptFor)
            return true
        } catch {
            return false
        }
    }

    public func sendShared(_ text: String, attachments: DraftAttachments, to expected: String) async throws {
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
    }

    public func write(_ words: String, focus: Bool = true) {
        guard !words.isEmpty else { return }
        editMessage(message.appending(words))
        if focus, question == nil { drafted += 1 }
    }

    public func keepDictation(_ words: String, for target: ChatTarget) {
        guard !words.isEmpty, target.chat == ObjectIdentifier(self), store?.draftCommands(for: self) != nil else { return }
        if target.question != nil, target == replyTarget {
            draft = TalkWords.joined(draft, words)
        } else if sameDraft(as: target) {
            recoverWords(words)
        } else if let key = target.draftKey {
            appendDraft(words, to: key)
        }
    }

    private func appendDraft(_ words: String, to key: String) {
        store?.draftCommands(for: self)?.send("chat.appendDraft", ["sessionId": .string(session), "key": .string(key), "text": .string(words)])
    }

    private func editMessage(_ value: Message) {
        guard message != value else { return }
        message = value
        draftMessage = nil
        saveDraft()
    }

    private func saveDraft() {
        let waiting = readingDraft
        readingDraft = nil
        draftRestored = false
        if case let .pending(_, held?) = waiting {
            // The message changed before its stored draft came. The words that waited for it join now, and
            // that change saves both.
            write(held, focus: false)
            return
        }
        if let draftKey { save(message, for: draftKey) }
    }

    private func save(_ value: Message, for key: String, expected: Message? = nil) {
        guard let commands = store?.draftCommands(for: self) else { return }
        var fields: [String: JSONValue] = ["sessionId": .string(session), "key": .string(key), "draft": value.stored]
        if let expected { fields["expected"] = expected.stored }
        commands.send("chat.saveDraft", fields)
    }

    private func acknowledge(_ submitted: Message, for key: String?) {
        guard let key else { return }
        save(Message(), for: key, expected: submitted)
        // The conversation may already be open again in a new editor.
        guard key == draftKey else { return }
        if case let .pending(_, fallback) = readingDraft {
            readDraft(key, fallback: fallback)
        } else if draftRestored, message == submitted {
            message = Message()
            draftRestored = false
        }
    }

    private func replaceAttachments() {
        attachments.discard()
        attachments = DraftAttachments()
        draftMessage = nil
    }

    private var messageBegun: Bool {
        sendingAttachments === attachments || quote != nil || !attachments.isEmpty
    }

    private func followDraft(_ key: String?, snapshot: Bool = false) {
        if key == draftKey {
            guard snapshot, case .failed = readingDraft, message.text.isEmpty, !messageBegun else { return }
        } else if let previous = draftKey {
            if case let .pending(_, held?) = readingDraft { appendDraft(held, to: previous) }
            readingDraft = nil
            draftKey = nil
            replaceAttachments()
            draftRestored = false
            message = Message()
        }
        guard let key else { return }
        draftKey = key
        guard message.text.isEmpty, quote == nil else {
            saveDraft()
            return
        }
        readDraft(key)
    }

    private func readDraft(_ key: String, fallback: String? = nil) {
        guard let commands = store?.draftCommands(for: self) else { return }
        let read = UUID()
        readingDraft = .pending(read, fallback: fallback)
        commands.request("chat.draft", ["sessionId": .string(session), "key": .string(key)]) { [weak self] result in
            guard let self, case let .pending(id, fallback) = readingDraft, id == read else { return }
            readingDraft = nil
            // The stored draft is shown when nothing was begun here, and also when words are about to be saved over it.
            if draftKey == key, message.text.isEmpty, !messageBegun || fallback != nil, store?.draftCommands(for: self) != nil {
                if case let .success(event) = result, case let .object(value) = event.payload["draft"], let text = value["text"]?.stringValue {
                    restoreDraft(Message(text: text, literal: value["literal"] == .bool(true), quote: quote ?? value["quote"]?.stringValue))
                } else if case .failure = result {
                    readingDraft = .failed
                }
            }
            if let fallback { recoverWords(fallback) }
        }
    }

    private func restoreDraft(_ value: Message) {
        message = value
        draftMessage = nil
        draftRestored = true
    }

    private func recoverWords(_ words: String) {
        switch readingDraft {
        case let .pending(id, fallback): readingDraft = .pending(id, fallback: TalkWords.joined(fallback ?? "", words))
        case .failed:
            // Keep the words locally without overwriting a draft we couldn't read.
            restoreDraft(message.appending(words))
        case nil: write(words, focus: false)
        }
    }

    public func picture(_ picture: ChatPicture, small: Bool, filling pixels: CGSize? = nil) async -> CGImage? {
        guard store != nil, !picture.name.isEmpty else { return nil }
        let key = ChatPictureLoads.Key(session: session, name: picture.name, small: small)
        if let kept = ChatPictureLoads.kept(key), kept.fills(pixels) {
            return kept.image
        }
        for _ in 0 ..< 2 {
            guard let file = await pictureLoads.file(key, fetch: { [weak self] in await self?.fetchFile(key) }) else { return nil }
            if let decoded = await ChatPictureLoads.decode(file, filling: pixels) {
                guard store != nil, !Task.isCancelled else { return nil }
                ChatPictureLoads.keep(decoded, as: key)
                return decoded.image
            }
        }
        return nil
    }

    public func keptPicture(_ picture: ChatPicture, small: Bool) -> CGImage? {
        guard store != nil else { return nil }
        return ChatPictureLoads.kept(ChatPictureLoads.Key(session: session, name: picture.name, small: small))?.image
    }

    public func pictureFile(_ picture: ChatPicture) async throws -> URL {
        guard let link else { throw RuntimeError.unavailable }
        return try await link.picture(picture.name, small: false)
    }

    private func fetchFile(_ key: ChatPictureLoads.Key) async -> URL? {
        guard let link else { return nil }
        do {
            return try await link.picture(key.name, small: key.small)
        } catch is CancellationError {
            return nil
        } catch {
            Logger.app.debug("A picture of a chat did not come: \(error.localizedDescription, privacy: .public)")
            return nil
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
                if case let .insert(index, _) = change, !(0 ... kept.count).contains(index) {
                    renew()
                    return
                }
                apply(change, questions: &questions)
            }
            if let questions { updateQuestions(questions) }
            if let outline = update.outline {
                guard (0 ... rows.count).contains(outline.from) else { return renew() }
                withMutation(keyPath: \.items) {
                    rows.replaceSubrange(outline.from..., with: outline.rows)
                }
            }
            revision = update.revision
            put(\.isEmpty, kept.isEmpty)
        }
    }

    private func changeDestination(_ next: String) {
        guard destination != next else { return }
        // A provider can rebuild the same conversation. Retire questions against the old draft
        // before following the new key. Never transfer a decision to a replacement question.
        if draftKey != nil {
            updateQuestions([])
        } else {
            replies.removeAll()
            if !destination.isEmpty { replaceAttachments() }
        }
        destination = next
        writings.removeAll()
    }

    private func updateQuestions(_ next: [ChatAsk], snapshot: Bool = false) {
        for reply in replies where !next.contains(reply.ask) {
            if let words = reply.unsent { recoverWords(words) }
        }
        replies = next.map { ask in
            guard let kept = replies.first(where: { $0.ask == ask }) else { return Reply(ask) }
            if snapshot, kept.state == .sent { kept.state = .unconfirmed }
            return kept
        }
    }

    private func show(_ snapshot: ChatSnapshot) {
        changeDestination(snapshot.destination)
        followDraft(snapshot.facts.draftKey, snapshot: true)
        updateQuestions(snapshot.asks, snapshot: true)
        revision = snapshot.revision
        put(\.loaded, true)
        put(\.state, snapshot.state)
        put(\.now, snapshot.now)
        put(\.facts, snapshot.facts)
        if kept != snapshot.items || rows != snapshot.rows {
            withMutation(keyPath: \.items) {
                kept = snapshot.items
                rows = snapshot.rows
            }
        }
        var live: [String: ChatWriting] = [:]
        for item in kept {
            live[item.id] = writing(for: item)
        }
        writings = live
        put(\.queued, snapshot.queued)
        put(\.tasks, snapshot.tasks)
        put(\.commands, snapshot.commands)
        put(\.settings, snapshot.settings)
        put(\.peers, snapshot.peers)
        put(\.workingHelpers, snapshot.helpers)
        put(\.isEmpty, kept.isEmpty)
    }

    private func writing(for item: ChatItem) -> ChatWriting? {
        guard let text = item.liveText else { return nil }
        guard let writing = writings[item.id] else { return ChatWriting(text) }
        writing.set(text)
        return writing
    }

    private func put<Value: Equatable>(_ part: ReferenceWritableKeyPath<SessionChat, Value>, _ value: Value) {
        if self[keyPath: part] != value {
            self[keyPath: part] = value
        }
    }

    private func apply(_ change: ChatChange, questions: inout [ChatAsk]?) {
        switch change {
        case let .insert(index, items):
            withMutation(keyPath: \.items) { kept.insert(contentsOf: items, at: index) }
            for item in items {
                writings[item.id] = writing(for: item)
            }
        case let .item(item):
            withMutation(keyPath: \.items) {
                if let index = kept.lastIndex(where: { $0.id == item.id }) {
                    kept[index] = item
                } else {
                    kept.append(item)
                }
            }
            writings[item.id] = writing(for: item)
        case let .text(id, more), let .toolText(id, more, _):
            guard let index = kept.lastIndex(where: { $0.id == id }) else { return }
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
                        guard clip.head >= 0, clip.tail >= 0, clip.head <= units.count - clip.tail else { return }
                        words = String(decoding: units.prefix(clip.head), as: UTF16.self) + clip.separator
                            + String(decoding: units.suffix(clip.tail), as: UTF16.self)
                        writing?.set(words)
                    } else {
                        words = writing?.append(more) ?? output + more
                    }
                    tool.detail = .command(command: command, output: words, background: background)
                default: return
                }
                body = .tool(tool)
            default: return
            }
            if firstWords || writing == nil {
                withMutation(keyPath: \.items) { kept[index].body = body }
            } else {
                kept[index].body = body
            }
        case let .remove(id):
            withMutation(keyPath: \.items) { kept.removeAll { $0.id == id } }
            writings[id] = nil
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
            followDraft(facts.draftKey)
            put(\.facts, facts)
        case let .state(state, now):
            put(\.state, state)
            put(\.now, now)
        case let .reset(destination):
            changeDestination(destination)
            questions = nil
            clearHistory()
        }
    }

    private func clearHistory() {
        if !kept.isEmpty || !rows.isEmpty {
            withMutation(keyPath: \.items) {
                kept = []
                rows = []
            }
        }
        writings = [:]
        put(\.tasks, [])
        put(\.workingHelpers, [])
        put(\.isEmpty, true)
    }

    private func renew() {
        closeLink()
        reopenIfNeeded()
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
