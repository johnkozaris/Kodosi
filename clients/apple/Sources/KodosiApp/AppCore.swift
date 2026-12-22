import Foundation
import KodosiBridge
import KodosiDesign
import Observation

/// What the Mac and the iPhone app both hold, and how both follow the runtime. Each app adds its own parts in a subclass.
@MainActor
@Observable
open class AppCore {
    public enum Phase: Equatable {
        case launching, ready, failed(String)
        /// A host of another version of Kodosi still runs on this Mac.
        case hostOutdated(RuntimeStartFailure)
    }

    public var phase = Phase.launching
    public private(set) var updateRequired = false
    public var updateNoticeDismissed = false
    public private(set) var accountKnown = false
    public private(set) var accountEpoch: UInt64 = 0

    public let commands: CommandSink
    public let runtime: RuntimeHandle
    public let account: AccountStore
    public let power: PowerStore
    public let people: PeopleStore
    public let projects: ProjectStore
    public let sessions: SessionStore
    public let dosi: DosiStore
    public let approvals: SharingApprovals
    public let notes: MyNotes
    @ObservationIgnored private var launchers: [String: LauncherState] = [:]
    @ObservationIgnored private var network: NetworkWatch?
    @ObservationIgnored private var routeChanged = false

    public init(commands: CommandSink, runtime: RuntimeHandle, sessions: SessionStore, dosi: DosiStore, browser: String) {
        self.commands = commands
        self.runtime = runtime
        self.sessions = sessions
        self.dosi = dosi
        account = AccountStore(commands: commands, browser: browser)
        power = PowerStore(commands: commands)
        people = PeopleStore(commands: commands)
        projects = ProjectStore(commands: commands)
        approvals = SharingApprovals(commands: commands)
        notes = MyNotes(commands: commands)
        commands.onFailure = { [weak self] message in self?.show(message) }
        account.notify = { [weak self] message in self?.show(message) }
        projects.notify = { [weak self] message in self?.show(message) }
        approvals.notify = { [weak self] message in self?.show(message) }
        sessions.failed = { [weak self] error in self?.show(error) }
        projects.isFront = { [weak self] in self?.inFront == true }
    }

    open var inFront: Bool { true }

    /// The runtime hears of a new network now, or at the next `reportNetwork`.
    open var followsNetwork: Bool { true }

    open func show(_: String) {}

    open func accountChanged(from _: (userId: String?, epoch: UInt64)?, by _: RuntimeEvent) {}

    open func becameReady(_: RuntimeEvent) throws {}

    open func authChanged(_: RuntimeEvent, from _: SignInStage) {}

    /// False when the failure already shows in its own place.
    open func showsError(_: RuntimeEvent, absorbed: Bool, from _: SignInStage) -> Bool {
        !absorbed
    }

    /// A person who said No themselves gets no message about it.
    public func show(_ error: any Error) {
        switch error {
        case is CancellationError, RuntimeError.declined: return
        default: show(error.localizedDescription)
        }
    }

    open func start() {
        guard !runtime.active else { return }
        network = NetworkWatch { [weak self] in
            self?.routeChanged = true
            self?.reportNetwork()
        }
        runtime.start(commandSink: commands, receive: { [weak self] in try self?.receive($0) }) { [weak self] outcome in
            self?.finishStart(outcome)
        }
    }

    open func finishStart(_ outcome: RuntimeHandle.StartOutcome) {
        switch outcome {
        case .started: break
        case .incompatibleRuntime: failDamaged()
        case let .failed(failure): fail(failure)
        }
    }

    open func retry() {
        phase = .launching
        shutdown { [weak self] in
            guard let self else { return }
            accountKnown = false
            accountEpoch = 0
            commands.setAccount(userId: nil, epoch: 0)
            start()
        }
    }

    public func fail(_ failure: RuntimeStartFailure?) {
        fail(failure?.message ?? String(localized: "Kodosi could not start."))
    }

    private func failDamaged() {
        fail(String(localized: "This copy of Kodosi is damaged. Install it again."))
    }

    private func fail(_ message: String) {
        if case .failed = phase { return }
        stop(in: .failed(message))
    }

    public func stop(in phase: Phase) {
        shutdown()
        self.phase = phase
    }

    open func shutdown(completion: @escaping @MainActor () -> Void = {}) {
        network = nil
        account.endSignIn()
        resetStores(userId: nil)
        notes.release()
        SpeechAccount.shared.reset(commands)
        commands.cancelPending(RuntimeError.timedOut)
        commands.transport = nil
        runtime.stop(completion: completion)
    }

    public func reportNetwork() {
        guard routeChanged, phase == .ready, followsNetwork else { return }
        routeChanged = !CommandSink.didAcceptSynchronously(commands.send("app.network"))
    }

    open func resetStores(userId: String?) {
        launchers.removeAll()
        account.reset(userId: userId)
        power.forgetComputers()
        people.reset(userId: userId)
        projects.reset(userId: userId)
        approvals.reset()
        MessageReader.shared.stop()
        dosi.reset()
        sessions.reset()
    }

    private func acceptAccount(_ event: RuntimeEvent) -> Bool {
        if !accountKnown || event.accountEpoch > accountEpoch {
            guard ["auth.ready", "auth.required", "system.ready"].contains(event.type) else { return false }
            let before = accountKnown ? (account.userId, accountEpoch) : nil
            resetStores(userId: event.accountUserId)
            accountKnown = true
            accountEpoch = event.accountEpoch
            commands.setAccount(userId: event.accountUserId, epoch: event.accountEpoch)
            SpeechAccount.shared.reset(commands)
            accountChanged(from: before, by: event)
        }
        return event.accountEpoch == accountEpoch && event.accountUserId == account.userId
    }

    open func refresh() {
        sessions.list()
        guard account.userId != nil else { return }
        commands.perform("auth.refresh")
        refreshAccount()
    }

    private func refreshAccount() {
        commands.perform("friends.refresh")
        commands.perform("devices.refresh")
        commands.perform("project.list")
    }

    open func launcher(for computer: String) -> LauncherState {
        if let known = launchers[computer] {
            return known
        }
        let made = LauncherState(commands: commands, computer: computer)
        launchers[computer] = made
        return made
    }

    /// The programs of the session's computer, unless it is somebody else's.
    open func launcher(of session: RuntimeSession) -> LauncherState? {
        guard session.isOwner, let host = session.hostDeviceId else { return nil }
        return launcher(for: host)
    }

    public final func receive(_ event: RuntimeEvent) throws {
        if event.type.hasPrefix("notes.") {
            notes.receive(event)
            return
        }
        guard acceptAccount(event) else { return }
        let delivery = commands.receive(event)
        if event.type.hasSuffix(".error") {
            receiveError(event, delivery: delivery)
        } else {
            try dispatch(event)
        }
    }

    open func dispatch(_ event: RuntimeEvent) throws {
        switch event.type.prefix(while: { $0 != "." }) {
        case "system": try receiveSystem(event)
        case "auth": try receiveAuth(event)
        case "devices": try account.receiveDevices(event)
        case "connection": try account.receiveConnection(event)
        case "power": try power.receive(event)
        case "sessions", "session", "document": try sessions.receive(event)
        case "friends": try people.receive(event)
        case "project", "projects": try projects.receive(event)
        case "dosi":
            try dosi.receive(event)
            if event.type == "dosi.canvases" {
                sessions.observe(dosiCanvases: dosi.canvases)
            }
        case "speech": SpeechAccount.shared.receive(event)
        case "sharing": try approvals.receive(event)
        default: break
        }
    }

    private func receiveSystem(_ event: RuntimeEvent) throws {
        if event.type == "system.updateRequired" {
            updateRequired = true
            return
        }
        guard event.type == "system.ready" else { return }
        let version: UInt32 = try event.value("protocolVersion")
        guard version == RuntimeHandle.expectedProtocolVersion else { return failDamaged() }
        // A new host connection, a gap in the events and a full inbox all recover through this snapshot.
        SpeechAccount.shared.interruptStreams()
        sessions.links.renewAfterLoss()
        sessions.chats.reopenWatched()
        notes.renewAfterLoss()
        approvals.reset()
        phase = .ready
        try becameReady(event)
        reportNetwork()
        refresh()
    }

    private func receiveAuth(_ event: RuntimeEvent) throws {
        let stage = account.stage
        try account.receiveAuth(event)
        authChanged(event, from: stage)
        switch event.type {
        case "auth.ready":
            sessions.list()
            refreshAccount()
        case "auth.required":
            sessions.list()
        default:
            break
        }
    }

    private func receiveError(_ event: RuntimeEvent, delivery: CommandSink.Delivery) {
        sessions.absorb(error: event)
        guard delivery == .app, !["provider.", "canvas.", "document.", "app."].contains(where: event.type.hasPrefix),
              !["project.act", "meeting.reply"].contains(event.string("operation") ?? "") else { return }
        people.absorb(error: event)
        let message = event.string("message") ?? String(localized: "That did not work.")
        let stage = account.stage
        let absorbed = account.absorb(error: event, message: message)
        guard showsError(event, absorbed: absorbed, from: stage), !event.failedQuietly else { return }
        show(message)
    }
}

public extension AppCore {
    var canvas: CanvasStore {
        sessions.canvas
    }

    var chats: ChatStore {
        sessions.chats
    }

    var documentPages: CanvasDocumentPages {
        sessions.documentPages
    }

    func personName(_ id: String) -> String {
        people.name(of: id, account: account, projects: projects) ?? String(localized: "Guest")
    }

    func viewers(of session: RuntimeSession) -> [AvatarStack.Person] {
        (session.connectedUsers ?? []).filter { $0 != account.userId }.map { AvatarStack.Person(id: $0, name: personName($0)) }
    }
}
