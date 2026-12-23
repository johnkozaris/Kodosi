import Foundation

// Every view that reads the model reads what it inherits.
@_exported import KodosiApp
import KodosiBridge
import KodosiDesign
import Observation
import SwiftUI

/// The parts of the iPhone app, and how they follow each other.
@Observable
final class AppModel: AppCore {
    let lock: AppLock
    let visits: SessionVisits
    let dosiTalk: DosiTalk
    let push: PushNotifications
    let shares: Shares
    let activity: AppActivity

    var asked: Asked? {
        didSet {
            forgetting?.cancel()
            joinAsAsked()
            guard asked == .talk else { return }
            forgetting = Task { [weak self] in
                try? await Task.sleep(for: .seconds(20))
                if !Task.isCancelled { self?.asked = nil }
            }
        }
    }

    /// The computer whose Dosi the person chose here.
    var dosiDevice: String?

    @ObservationIgnored private var forgetting: Task<Void, Never>?
    @ObservationIgnored private var projectScreens: [String: ProjectScreenState] = [:]

    init(shareInbox: ShareInbox? = .shared, lock: AppLock = AppLock()) {
        self.lock = lock
        let commands = CommandSink()
        let runtime = RuntimeHandle()
        let sessions = SessionStore(commands: commands, runtime: runtime, style: { TerminalAppearance.style(look: $0) })
        visits = SessionVisits(sessions: sessions)
        dosiTalk = DosiTalk(commands: commands, runtime: runtime)
        push = PushNotifications(commands: commands)
        shares = Shares(inbox: shareInbox)
        activity = AppActivity(commands: commands, talk: dosiTalk)
        super.init(commands: commands, runtime: runtime, sessions: sessions, dosi: DosiStore(commands: commands), browser: "app")
        sessions.settled = { [visits, push, unowned sessions] _ in
            visits.settle()
            push.remember(sessions.entries)
        }
        // An old list says nothing about the notifications.
        sessions.completed = { [push] in push.settle($0) }
        dosiTalk.notify = { [weak self] in self?.show($0) }
        dosiTalk.changed = { [weak self] in self?.reportActivity() }
        push.chosen = { [weak self] in self?.asked = $0 }
        shares.listen { [weak self] in
            if self?.inFront == true { self?.resolveShares() }
        }
    }

    // MARK: What is on the screen

    override var locked: Bool { lock.locked }

    override var inFront: Bool {
        activity.scene == .active && !locked
    }

    override var screen: ScreenReport {
        ScreenReport(sessionIds: [visits.watchingSessionId, viewedDosiCanvas].compactMap(\.self),
                     dosi: visits.onDosi && inFront && visits.openDosiCanvas == nil, project: projects.reading, watching: inFront)
    }

    override var viewedDosiCanvas: String? {
        guard visits.onDosi, inFront else { return nil }
        return visits.openDosiCanvas ?? dosiCanvas.flatMap { $0.canOpen ? $0.id : nil }
    }

    override func followed() -> [Follower] {
        super.followed() + [
            Follower { [weak self] in self?.shareTerms } act: { [weak self] _ in self?.resolveShares() },
        ]
    }

    func projectScreen(_ projectId: String) -> ProjectScreenState {
        if let screen = projectScreens[projectId] {
            return screen
        }
        let screen = ProjectScreenState()
        projectScreens[projectId] = screen
        return screen
    }

    // MARK: Start and end, in front and in the background

    override func start() {
        guard !runtime.active else { return }
        do {
            try RuntimeEnvironment.install()
        } catch {
            phase = .failed(error.localizedDescription)
            return
        }
        super.start()
    }

    override func shutdown(completion: @escaping @MainActor () -> Void = {}) {
        endDosiTalk()
        activity.reset()
        super.shutdown(completion: completion)
    }

    func sceneChanged(to scene: ScenePhase) {
        lock.sceneChanged(to: scene)
        activity.enter(scene)
        reportActivity()
        switch scene {
        case .active:
            push.refresh()
            if phase == .ready { lookAgain() }
        case .background:
            visits.closeLeft()
        default:
            break
        }
    }

    private func reportActivity() {
        guard phase == .ready else { return }
        activity.report()
        reportNetwork()
    }

    override var followsNetwork: Bool { activity.runs }

    // MARK: The account

    override func resetStores(userId: String?) {
        if account.userId != nil {
            endDosiTalk()
        }
        projectScreens.removeAll()
        super.resetStores(userId: userId)
        visits.reset()
        shares.reset()
        dosiDevice = nil
    }

    override func accountChanged(from before: (userId: String?, epoch: UInt64)?, by event: RuntimeEvent) {
        if event.type != "system.ready" {
            activity.reset()
            reportActivity()
        }
        if let before = before?.userId, before != event.accountUserId {
            forgetAsked()
            push.forgetDelivered()
        }
    }

    override func becameReady(_: RuntimeEvent) {
        activity.reset()
        reportActivity()
    }

    override func signInChanged(from _: AccountState) {
        push.accountChanged(ready: account.isReady)
        if account.state.step == .signedOut {
            forgetAsked()
            endDosiTalk()
        } else {
            checkDosiTalkAccess()
        }
        joinAsAsked()
    }

    private func forgetAsked() {
        if asked?.outlivesAccount == false { asked = nil }
    }

    override func dispatch(_ event: RuntimeEvent) throws {
        try super.dispatch(event)
        switch event.type {
        case "devices.list", "devices.hosts":
            checkDosiTalkAccess()
        case "dosi.status" where !dosi.status.takesMessages:
            dosiTalk.end()
        case let type where type.hasPrefix("talk."):
            try dosiTalk.receive(event)
        default:
            break
        }
    }

    // MARK: New sessions

    override var lastComputer: String? {
        get { UserDefaults.standard.string(forKey: "terminals.lastComputer") }
        set { UserDefaults.standard.set(newValue, forKey: "terminals.lastComputer") }
    }

    override var preferredPlace: NewSession.Place? {
        let online = account.computers.map(\.deviceId)
        return (online.first { $0 == lastComputer } ?? online.first).map(NewSession.Place.computer)
    }

    // MARK: Dosi

    override var dosiComputer: DosiComputer? {
        if let current = dosiTalk.computer {
            return current
        }
        if let dosiDevice {
            return trustedDosiComputer(dosiDevice)
        }
        let computers = dosiComputers
        return computers.first { $0.device == dosi.snapshot?.last?.device } ?? computers.first
    }

    override func reachesDosi(on computer: DosiComputer?, withFiles: Bool) -> Bool {
        guard let computer, !lock.locked, dosi.status.takesMessages, trustedDosiComputer(computer.device) != nil else { return false }
        return !withFiles || dosiTakesFiles(on: computer)
    }
}
