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
    /// All sessions, in the order of the list. The hidden and the closing ones come last.
    public private(set) var entries: [RuntimeSession] = [] {
        didSet { changed(oldValue) }
    }

    /// The list as a person sees it.
    public private(set) var computers: [SessionComputer] = []
    /// No session is missing now.
    public private(set) var complete = false
    /// None was missing once, so an empty list means that there is none.
    public private(set) var listed = false
    @ObservationIgnored private var dosiCanvases: [RuntimeSession] = []
    /// The order that the person chose, until the runtime has it.
    @ObservationIgnored private var arrangement: [String]?

    @ObservationIgnored public let commands: CommandSink
    public let canvas: CanvasStore
    public let chats: ChatStore
    @ObservationIgnored public let links: DocumentLinks
    @ObservationIgnored public let documentPages = CanvasDocumentPages()
    @ObservationIgnored public let live: LiveTerminals
    /// Runs for every change of the list, also when it empties, before anything else reads it.
    @ObservationIgnored public var changed: (_ before: [RuntimeSession]) -> Void = { _ in }
    /// Runs for a new list of the runtime, once the canvases, chats and terminals follow it.
    @ObservationIgnored public var settled: (_ before: [RuntimeSession]) -> Void = { _ in }
    /// Runs for each list in which no session is missing.
    @ObservationIgnored public var completed: (_ sessions: [RuntimeSession]) -> Void = { _ in }

    public init(
        commands: CommandSink, runtime: RuntimeHandle, style: @escaping @MainActor (TerminalLook) -> TerminalStyle,
        beep: @escaping @MainActor () -> Void = {},
    ) {
        self.commands = commands
        links = DocumentLinks(commands: commands, videoPipes: runtime.videoPipes)
        canvas = CanvasStore(commands: commands, links: links)
        chats = ChatStore(commands: commands, links: links)
        live = LiveTerminals(runtime: runtime, commands: commands, style: style, beep: beep)
    }

    public func reset() {
        live.reconcile(with: [])
        entries = []
        computers = []
        dosiCanvases = []
        arrangement = nil
        complete = false
        listed = false
        documentPages.closeAll()
        observe()
    }

    public func session(_ id: String) -> RuntimeSession? {
        entries.first { $0.id == id }
    }

    public func sessions(_ ids: [String]) -> [RuntimeSession] {
        ids.compactMap(session)
    }

    public func receive(_ event: RuntimeEvent) throws {
        switch event.type {
        case "sessions.snapshot":
            try event.sessionList.map(receive)
        case "session.file":
            try live.receiveFile(event)
        case let type where type.hasPrefix("document."):
            links.receive(event)
        default:
            break
        }
    }

    private func receive(_ list: SessionList) throws {
        let (sessions, before) = (list.sessions, entries)
        guard Set(sessions.map(\.id)).count == sessions.count else {
            throw RuntimeError.invalidResponse(String(localized: "Kodosi got a session list it cannot read."))
        }
        if sessions != before { entries = sessions }
        show(arrangement.map(list.computers.arranged) ?? list.computers)
        if complete != list.complete { complete = list.complete }
        if complete, !listed { listed = true }
        if sessions != before {
            observe()
            live.reconcile(with: sessions)
            settled(before)
        }
        if complete { completed(sessions) }
    }

    private func show(_ list: [SessionComputer]) {
        if computers != list { computers = list }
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

    public func refresh() async {
        _ = try? await commands.request("session.list")
    }

    public func start(_ session: SessionStart) async throws -> String? {
        try await commands.request("session.create", session.json).string("sessionId")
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

    /// Puts the sessions of a folder in this order.
    public func arrange(_ ids: [String], in folder: SessionFolder) {
        arrange(ids, "session.arrange", ["folderId": .string(folder.id), "sessionIds": .strings(ids)])
    }

    /// Puts the folders of a computer in this order.
    public func arrange(folders ids: [String]) {
        arrange(ids, "session.arrangeFolders", ["folderIds": .strings(ids)])
    }

    private func arrange(_ ids: [String], _ operation: String, _ fields: JSONValue) {
        let before = computers
        arrangement = ids
        show(before.arranged(ids))
        commands.request(operation, fields) { [weak self] result in
            guard let self, arrangement == ids else { return }
            arrangement = nil
            if case let .failure(error) = result {
                show(before)
                commands.report(error)
            }
        }
    }

    public func markUnread(_ session: RuntimeSession, _ unread: Bool) {
        commands.perform("session.unread", ["sessionId": .string(session.id), "unread": .bool(unread)])
    }

    public func mutate(_ operation: String, session target: RuntimeSession, fields: JSONValue = [:]) async throws {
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

    private func act(_ operation: String, on session: RuntimeSession, fields: JSONValue = [:]) {
        commands.attempt { [weak self] in try await self?.mutate(operation, session: session, fields: fields) }
    }
}
