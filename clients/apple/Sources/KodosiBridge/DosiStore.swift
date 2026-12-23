import Foundation
import Observation

@MainActor
@Observable
public final class DosiStore {
    public private(set) var snapshot: DosiSnapshot?
    public private(set) var canvases: [RuntimeSession] = []
    public private(set) var earlier = false
    public private(set) var loadingEarlier = false
    public private(set) var seenTurn: String?
    private let unsent: UnsentWords
    public private(set) var attachments = DraftAttachments()
    public private(set) var sending = false
    public private(set) var openQuestions: [DosiItem] = []
    public private(set) var hasItems = false

    @ObservationIgnored private let commands: CommandSink
    @ObservationIgnored private var primed = false
    @ObservationIgnored private var kept: [DosiItem] = []
    @ObservationIgnored private var plan: [DosiRowPlan]?
    @ObservationIgnored private var writings: [String: ChatWriting] = [:]

    public init(commands: CommandSink) {
        self.commands = commands
        unsent = UnsentWords(commands: commands)
    }

    public var draft: String {
        get { unsent.text }
        set { unsent.text = newValue }
    }

    public var items: [DosiItem] {
        access(keyPath: \.items)
        return kept
    }

    public var rows: [DosiRowPlan] {
        access(keyPath: \.rows)
        if let plan { return plan }
        let next = DosiRowPlan.plan(kept, in: self)
        plan = next
        return next
    }

    private func invalidateRows() {
        guard plan != nil else { return }
        withMutation(keyPath: \.rows) { plan = nil }
    }

    public func writing(_ item: String) -> ChatWriting? {
        writings[item]
    }

    public var state: DosiSnapshot.State {
        snapshot?.state ?? .unavailable
    }

    public var canSend: Bool {
        state == .idle || busy
    }

    public var busy: Bool {
        state == .working || state == .stopping
    }

    /// There is something in the box.
    public var typed: Bool {
        !unsent.isBlank || !attachments.isEmpty
    }

    /// What is in the box can go.
    public var complete: Bool {
        typed && !sending && attachments.preparing == 0
    }

    public var workingHere: Bool {
        snapshot?.workingHere == true
    }

    public var queued: [DosiQueued] {
        snapshot?.queued ?? []
    }

    public func waiting(_ item: DosiItem) -> DosiAsk? {
        snapshot?.asks.first { $0.item == item.id }
    }

    public var unseen: Bool {
        guard !busy, let last = items.last, last.turn != seenTurn else { return false }
        if case .person = last.body {
            return false
        }
        return true
    }

    public var pending: Bool {
        guard state == .working, snapshot?.remote == nil,
              !canvases.contains(where: { $0.kind == .local && $0.canvas?.desktopRevision != nil }) else { return false }
        switch items.last?.body {
        case let .question(question)?: return !question.open
        case let body?: return !body.live
        case nil: return true
        }
    }

    public func reset() {
        invalidateRows()
        snapshot = nil
        canvases = []
        show([])
        earlier = false
        loadingEarlier = false
        seenTurn = nil
        primed = false
        unsent.forget()
        attachments.discard()
        attachments = DraftAttachments()
        sending = false
    }

    public func see() {
        seenTurn = items.last?.turn
    }

    public func receive(_ event: RuntimeEvent) throws {
        switch event.type {
        case "dosi.snapshot": try apply(event.value("dosi"))
        case "dosi.item": try upsert(event.value("item"))
        case "dosi.canvases":
            let next: [RuntimeSession] = try event.value("canvases")
            if canvases != next {
                canvases = next
                invalidateRows()
            }
        default: break
        }
    }

    public func canvas(on device: String?) -> RuntimeSession? {
        device.flatMap { device in canvases.first { $0.hostDeviceId == device } }
    }

    public func canvas(showing tool: DosiTool, on computer: String?) -> (session: RuntimeSession, item: CanvasShown)? {
        guard let destination = tool.target?.canvas else { return nil }
        let owners = canvases.filter { session in
            guard session.isDosi, session.isOwner else { return false }
            if let device = destination.device {
                return !device.isEmpty && session.kind == .remote && session.hostDeviceId == device
            }
            return computer == nil && session.kind == .local
        }
        guard owners.count == 1, let session = owners.first, let item = session.canvas?.shown(by: tool) else { return nil }
        return (session, item)
    }

    /// Adds words that the person said.
    public func write(_ words: String) {
        unsent.append(words)
    }

    public func ask(about words: String) {
        let written = draft.trimmingCharacters(in: .whitespacesAndNewlines)
        draft = written.isEmpty ? words : written + "\n" + words
    }

    public func question(forTerminal session: RuntimeSession) -> (DosiItem, DosiQuestion)? {
        for item in openQuestions.reversed() {
            guard case let .question(question) = item.body, let reference = question.terminal else { continue }
            if refers(reference, to: session.id, named: session.name) {
                return (item, question)
            }
        }
        return nil
    }

    private func apply(_ next: DosiSnapshot) {
        let replaced = next.conversation?.id != snapshot?.conversation?.id
        let wasBusy = busy
        snapshot = next
        unsent.open(.dosi)
        if wasBusy != busy { invalidateRows() }
        if !replaced, next.earlier, let first = next.items.first, let start = kept.firstIndex(where: { $0.id == first.id }) {
            show(Array(kept[..<start]) + next.items)
        } else {
            show(next.items)
            earlier = next.earlier
        }
        if !primed, next.conversation != nil {
            primed = true
            if !busy {
                seenTurn = items.last?.turn
            }
        }
    }

    private func upsert(_ item: DosiItem) {
        guard let index = kept.firstIndex(where: { $0.id == item.id }) else {
            withMutation(keyPath: \.items) { kept.append(item) }
            itemsChanged()
            follow(item)
            return
        }
        if kept[index].grows(into: item) {
            kept[index] = item
        } else {
            withMutation(keyPath: \.items) { kept[index] = item }
            itemsChanged()
        }
        follow(item)
    }

    private func show(_ items: [DosiItem]) {
        if kept != items {
            withMutation(keyPath: \.items) { kept = items }
            itemsChanged()
        }
        let present = Set(kept.map(\.id))
        writings = writings.filter { present.contains($0.key) }
        kept.forEach(follow)
    }

    private func itemsChanged() {
        invalidateRows()
        let has = !kept.isEmpty
        if hasItems != has {
            hasItems = has
        }
        let next = kept.filter {
            if case let .question(question) = $0.body {
                question.open
            } else {
                false
            }
        }
        if next != openQuestions {
            openQuestions = next
        }
    }

    private func follow(_ item: DosiItem) {
        switch item.body {
        case let .text(text, true), let .reasoning(text, true, _):
            if let writing = writings[item.id] {
                writing.set(text)
            } else {
                writings[item.id] = ChatWriting(text)
            }
        default:
            writings[item.id] = nil
        }
    }

    @discardableResult
    public func submit(context: DosiContext, to computer: DosiComputer? = nil) async throws -> Bool {
        let attachments = attachments
        guard complete else { return false }
        let typed = draft
        let pictures = attachments.pictures
        let files = attachments.files
        sending = true
        attachments.holdForSend()
        defer {
            attachments.finishSend()
            if attachments === self.attachments {
                sending = false
            }
        }
        try await send(typed, context: context, to: computer, pictures: pictures.map(\.data), files: files.map(\.url))
        guard attachments === self.attachments else { return false }
        unsent.sent(typed)
        attachments.sent(pictures, files)
        return true
    }

    public func send(_ text: String, context: DosiContext, to computer: DosiComputer? = nil, pictures: [Data] = [], files: [URL] = []) async throws {
        let text = text.trimmingCharacters(in: .whitespacesAndNewlines)
        guard !text.isEmpty || !pictures.isEmpty || !files.isEmpty else { return }
        let owner = attachments
        @MainActor func send(_ written: [URL]) async throws {
            guard attachments === owner else { throw RuntimeError.unavailable }
            _ = try await commands.request("dosi.send", [
                "text": .string(text), "context": context.json, "device": computer.map { .string($0.device) },
                "pictures": written.isEmpty ? nil : .strings(written.map(\.path)), "files": files.isEmpty ? nil : .strings(files.map(\.path)),
            ])
        }
        if pictures.isEmpty {
            try await send([])
        } else {
            try await AgentPicture.withFiles(pictures, send)
        }
    }

    public func stop() {
        commands.perform("dosi.stop")
    }

    public func unqueue(_ queued: DosiQueued) {
        commands.perform("dosi.unqueue", ["queuedId": .string(queued.id)])
    }

    public func takeBack(_ item: DosiItem) {
        commands.perform("dosi.unqueue", ["queuedId": .string(item.id)])
    }

    public func use(_ on: Bool) {
        commands.perform("dosi.use", ["on": .bool(on)])
    }

    public func answer(_ item: DosiItem, choices: [String]) {
        guard openQuestions.contains(item) else { return }
        commands.perform("dosi.answer", ["itemId": .string(item.id), "choices": .strings(choices)])
    }

    public func renew() {
        commands.perform("dosi.new")
    }

    public func choose(_ change: AgentChoiceChange) async throws {
        _ = try await commands.request("dosi.setup", ["change": change.json])
    }

    public func read(_ file: DosiFile.Kind) async throws -> DosiFile {
        try await commands.request("dosi.file.read", ["file": .string(file.rawValue)]).value("file")
    }

    public func write(_ text: String?, to file: DosiFile.Kind, expectedRevision: String) async throws -> DosiFile {
        try await commands.request("dosi.file.write", [
            "file": .string(file.rawValue),
            "text": text.map(JSONValue.string) ?? .null,
            "expectedRevision": .string(expectedRevision),
        ]).value("file")
    }

    public func loadEarlier() async throws {
        guard earlier, !loadingEarlier, let first = items.first else { return }
        loadingEarlier = true
        defer { loadingEarlier = false }
        let page: DosiPage = try await commands.request("dosi.history", ["before": .string(first.id)]).value("page")
        guard kept.first?.id == first.id else { return }
        let present = Set(kept.map(\.id))
        show(page.items.filter { !present.contains($0.id) } + kept)
        earlier = page.earlier
    }
}

private extension DosiItem {
    func grows(into next: DosiItem) -> Bool {
        guard turn == next.turn, at == next.at, computer == next.computer else { return false }
        switch (body, next.body) {
        case let (.text(old, true), .text(new, true)), let (.reasoning(old, true, _), .reasoning(new, true, _)):
            return !old.isEmpty && new.hasPrefix(old)
        default:
            return false
        }
    }
}
