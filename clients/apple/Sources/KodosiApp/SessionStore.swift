import Foundation
import KodosiBridge
import KodosiDesign
import KodosiTerminal
import KodosiTerminalSessions
import Observation

/// The sessions of the account with their terminals, chats and canvases, and what a person can ask of a session.
@MainActor
@Observable
public final class SessionStore {
    public private(set) var entries: [RuntimeSession] = [] {
        didSet { changed(oldValue) }
    }

    public private(set) var loaded = false
    /// The runtime answered a request for the list, so an empty list means that there is no session.
    public private(set) var listed = false
    /// It answered since the last call of `stale`.
    @ObservationIgnored public private(set) var fresh = false
    /// The request for the list whose answer counts.
    @ObservationIgnored private var listing: UUID?
    @ObservationIgnored private var dosiCanvases: [RuntimeSession] = []
    /// The order that the person chose, until the runtime has it.
    @ObservationIgnored private var arrangement: [String]?

    @ObservationIgnored public let commands: CommandSink
    public let canvas: CanvasStore
    public let chats: ChatStore
    @ObservationIgnored public let links: DocumentLinks
    @ObservationIgnored public let documentPages = CanvasDocumentPages()
    @ObservationIgnored public let focus: TerminalProcessFocusCoordinator
    @ObservationIgnored public let live: TerminalSessionManager
    /// Runs for every change of the list, also when it empties, before anything else reads it.
    @ObservationIgnored public var changed: (_ before: [RuntimeSession]) -> Void = { _ in }
    /// Runs for a new list of the runtime, once the canvases, chats and terminals follow it.
    @ObservationIgnored public var settled: (_ before: [RuntimeSession]) -> Void = { _ in }
    /// Runs when the runtime answered the last request for the list.
    @ObservationIgnored public var refreshed: () -> Void = {}

    public init(
        commands: CommandSink, runtime: RuntimeHandle, style: @escaping @MainActor (TerminalLook) -> TerminalStyle,
        beep: @escaping @MainActor () -> Void = {},
    ) {
        self.commands = commands
        links = DocumentLinks(commands: commands, videoPipes: runtime.videoPipes)
        canvas = CanvasStore(commands: commands, links: links)
        chats = ChatStore(commands: commands, links: links)
        let focus = TerminalProcessFocusCoordinator(commands: commands)
        self.focus = focus
        live = TerminalSessionManager(
            runtimeHandle: runtime, commandSink: commands, style: style, beep: beep,
            onFocusResult: { sessionId, incarnation, requestId, accepted in
                focus.applyResult(sessionId: sessionId, runtimeIncarnationId: incarnation, requestId: requestId, accepted: accepted)
            },
        )
    }

    public func reset() {
        for session in entries {
            focus.releaseSession(sessionId: session.id)
        }
        live.reconcile(with: [])
        entries = []
        dosiCanvases = []
        arrangement = nil
        loaded = false
        listed = false
        fresh = false
        listing = nil
        documentPages.closeAll()
        observe()
    }

    public func session(_ id: String) -> RuntimeSession? {
        entries.first { $0.id == id }
    }

    public func receive(_ event: RuntimeEvent) throws {
        switch event.type {
        case "sessions.snapshot":
            try receiveList(event)
        case "session.file":
            live.receiveFile(event)
        case let type where type.hasPrefix("document."):
            links.receive(event)
        default:
            break
        }
    }

    private func receiveList(_ event: RuntimeEvent) throws {
        var received: [RuntimeSession] = try event.value("sessions")
        let incarnations = Dictionary(received.lazy.map { ($0.id, $0.incarnationId) }, uniquingKeysWith: { first, _ in first })
        guard incarnations.count == received.count else {
            throw RuntimeError.invalidResponse(String(localized: "Kodosi got a session list it cannot read."))
        }
        if let arrangement {
            received = received.arranging(arrangement)
        }
        if !loaded {
            loaded = true
        }
        guard received != entries else { return }
        let before = entries
        entries = received
        observe()
        for old in before where incarnations[old.id] != old.incarnationId {
            focus.releaseSession(sessionId: old.id)
        }
        live.reconcile(with: received)
        settled(before)
    }

    /// Dosi's canvases belong to sessions that are not in the list.
    public func observe(dosiCanvases canvases: [RuntimeSession]) {
        dosiCanvases = canvases
        observe()
    }

    private func observe() {
        let listed = entries + dosiCanvases
        let ids = Set(listed.map(\.id))
        canvas.observe(listed)
        documentPages.keep(ids)
        chats.keep(ids)
    }

    public func list() {
        let request = UUID()
        listing = request
        commands.request("session.list") { [weak self] result in
            guard let self, listing == request else { return }
            listing = nil
            listed = true
            guard case .success = result else { return }
            fresh = true
            refreshed()
        }
    }

    public func refresh() async {
        _ = try? await commands.request("session.list")
    }

    public func stale() {
        listing = nil
        fresh = false
    }

    public func start(_ session: SessionStart) async throws -> String? {
        try await commands.request("session.create", session.fields).string("sessionId")
    }

    public func open(_ id: String) async throws {
        _ = try await commands.request("session.openRemote", ["sessionId": .string(id)])
    }

    public func disconnect(_ id: String) {
        commands.perform("session.disconnect", ["sessionId": .string(id)])
    }

    public func pick(_ face: SessionFace, of id: String) {
        commands.perform("session.face", ["sessionId": .string(id), "face": .string(face.rawValue)])
    }

    public func arrange(_ ids: [String]) {
        let before = entries.map(\.id).filter(Set(ids).contains)
        arrangement = ids
        entries = entries.arranging(ids)
        commands.request("session.arrange", ["sessionIds": .array(ids.map(JSONValue.string))]) { [weak self] result in
            guard let self, arrangement == ids else { return }
            arrangement = nil
            if case let .failure(error) = result {
                entries = entries.arranging(before)
                commands.report(error)
            }
        }
    }

    public func markUnread(_ session: RuntimeSession, _ unread: Bool) {
        commands.perform("session.unread", ["sessionId": .string(session.id), "unread": .bool(unread)])
    }

    public func mutate(_ operation: String, session target: RuntimeSession, fields: [String: JSONValue] = [:]) async throws {
        try await commands.mutate(operation, session: target, current: session(target.id), fields: fields)
    }

    public func rename(_ session: RuntimeSession, to name: String) {
        let name = name.trimmingCharacters(in: .whitespacesAndNewlines)
        guard ProductInput.validName(name), name != session.name else { return }
        act("session.rename", on: session, fields: ["name": .string(name)])
    }

    public func close(_ session: RuntimeSession) {
        act("session.close", on: session)
    }

    public func hide(_ session: RuntimeSession) {
        act("session.hide", on: session)
    }

    public func interrupt(_ session: RuntimeSession) {
        act("session.interrupt", on: session)
    }

    public func continueTask(_ session: RuntimeSession) {
        act("session.continue", on: session)
    }

    public func showChanges(_ session: RuntimeSession) {
        act("session.changes", on: session)
    }

    public func changeAgent(_ change: AgentSettings, in session: RuntimeSession) {
        act("session.agent", on: session, fields: ["change": change.json])
    }

    public func leave(_ session: RuntimeSession) {
        act("session.leave", on: session)
    }

    private func act(_ operation: String, on session: RuntimeSession, fields: [String: JSONValue] = [:]) {
        commands.attempt { [weak self] in try await self?.mutate(operation, session: session, fields: fields) }
    }
}

private extension [RuntimeSession] {
    func arranging(_ ids: [String]) -> [RuntimeSession] {
        var seen: Set<String> = []
        let order = ids.filter { seen.insert($0).inserted }
        let moved = Dictionary(filter { seen.contains($0.id) }.map { ($0.id, $0) }, uniquingKeysWith: { first, _ in first })
        var next = order.compactMap { moved[$0] }.makeIterator()
        return map { moved[$0.id] == nil ? $0 : next.next() ?? $0 }
    }
}
