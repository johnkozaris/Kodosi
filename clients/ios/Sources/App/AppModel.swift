import Foundation

// Every view that reads the model reads what it inherits.
@_exported import KodosiApp
import KodosiBridge
import KodosiDesign
import notify
import Observation
import SwiftUI
import UIKit

@Observable
final class AppModel: AppCore {
    let lock: AppLock
    let visits: SessionVisits
    let dosiTalk: DosiTalk
    let push: PushNotifications
    let shareInbox: ShareInbox?
    @ObservationIgnored private var shareSignal: Int32 = -1
    var shareOwner: ShareInbox.Owner?
    var sendingShare: UUID?
    var pendingShares: [ShareInbox.Item] = []
    var reviewingShares = false
    var shareRoute: ShareRoute? {
        didSet { if shareRoute != nil { push.opened = nil } }
    }

    var dosiDevice: String?

    var openedInvite: String? {
        didSet { if openedInvite != nil { push.opened = nil } }
    }

    private(set) var talkWanted = false
    @ObservationIgnored private var talkWish: Task<Void, Never>?
    @ObservationIgnored private var openedJoin: String?

    @ObservationIgnored private var projectScreens: [String: ProjectScreenState] = [:]
    private var scene = ScenePhase.active
    private let presence = ActivityReport("app.presence")
    private let lifecycle = ActivityReport("app.lifecycle")
    @ObservationIgnored private var backgroundTask = UIBackgroundTaskIdentifier.invalid

    enum ShareRoute: Equatable {
        case dosi
        case session(String)
    }

    init(shareInbox: ShareInbox? = .shared, lock: AppLock = AppLock()) {
        self.shareInbox = shareInbox
        self.lock = lock
        let commands = CommandSink()
        let runtime = RuntimeHandle()
        let sessions = SessionStore(commands: commands, runtime: runtime, style: { TerminalAppearance.style(look: $0) })
        visits = SessionVisits(sessions: sessions)
        dosiTalk = DosiTalk(commands: commands, runtime: runtime)
        push = PushNotifications(commands: commands)
        super.init(commands: commands, runtime: runtime, sessions: sessions, dosi: DosiStore(commands: commands), browser: "app")
        // On iPad the app can stay active beside the sender, even with notifications turned off.
        notify_register_dispatch(ShareInbox.reminder, &shareSignal, .main) { [weak self] _ in
            MainActor.assumeIsolated {
                if self?.inFront == true { self?.resolveShares() }
            }
        }
        sessions.settled = { [visits, weak self] _ in
            visits.settle()
            self?.settleNotifications()
        }
        sessions.refreshed = { [weak self] in self?.settleNotifications() }
        dosiTalk.notify = { [weak self] in self?.show($0) }
        dosiTalk.changed = { [weak self] in self?.reportLifecycle() }
    }

    isolated deinit {
        if shareSignal >= 0 { notify_cancel(shareSignal) }
    }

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

    override var inFront: Bool {
        scene == .active && !locked
    }

    override var locked: Bool { lock.locked }

    func sceneChanged(to scenePhase: ScenePhase) {
        lock.sceneChanged(to: scenePhase)
        scene = scenePhase
        if scenePhase == .active {
            resolveShares()
        }
        if scenePhase == .background {
            sessions.stale()
            visits.closeLeft()
        }
        reportPresence()
        reportLifecycle()
        projects.markShownRead()
        if scenePhase == .active, dosiTalk.phase == .off {
            DosiTalkPresence.end()
        }
        if scenePhase == .active {
            push.refresh()
        }
        guard scenePhase == .active, phase == .ready else { return }
        refresh()
    }

    /// Takes back the notifications that the list no longer calls for. An old list says nothing about them.
    private func settleNotifications() {
        if sessions.fresh { push.settle(sessions.entries) }
    }

    private func reportPresence() {
        guard phase == .ready else { return }
        presence.report(scene == .background ? "away" : "kodosi", via: commands)
    }

    private func reportLifecycle() {
        guard phase == .ready else { return }
        guard scene == .background, dosiTalk.phase == .off else {
            endBackgroundTask()
            lifecycle.report("foreground", via: commands)
            reportNetwork()
            return
        }
        lifecycle.report("background", via: commands, prepare: { [weak self] in
            guard let self else { return }
            if backgroundTask == .invalid {
                backgroundTask = UIApplication.shared.beginBackgroundTask(withName: "Kodosi connections") { [weak self] in
                    self?.endBackgroundTask()
                }
            }
            await dosiTalk.finished()
        }, finished: { [weak self] in self?.endBackgroundTask() })
    }

    private func reportActivity() {
        resetActivity()
        reportPresence()
        reportLifecycle()
    }

    private func resetActivity() {
        presence.reset()
        lifecycle.reset()
        endBackgroundTask()
    }

    private func endBackgroundTask() {
        guard backgroundTask != .invalid else { return }
        UIApplication.shared.endBackgroundTask(backgroundTask)
        backgroundTask = .invalid
    }

    override var followsNetwork: Bool {
        scene != .background || dosiTalk.phase != .off
    }

    func projectScreen(_ projectId: String) -> ProjectScreenState {
        if let screen = projectScreens[projectId] {
            return screen
        }
        let screen = ProjectScreenState()
        projectScreens[projectId] = screen
        return screen
    }

    override var lastComputer: String? {
        get { UserDefaults.standard.string(forKey: "terminals.lastComputer") }
        set { UserDefaults.standard.set(newValue, forKey: "terminals.lastComputer") }
    }

    override var preferredPlace: NewSession.Place? {
        let online = account.computers.map(\.deviceId)
        return (online.first { $0 == lastComputer } ?? online.first).map(NewSession.Place.computer)
    }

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
        guard let computer, !lock.locked, dosiConnected, trustedDosiComputer(computer.device) != nil else { return false }
        return !withFiles || dosiTakesFiles(on: computer)
    }

    func refreshLaunchers() async {
        let launchers = account.computers.map { launcher(for: $0.deviceId) }
        await withDiscardingTaskGroup { group in
            for launcher in launchers {
                group.addTask { await launcher.refresh() }
            }
        }
    }

    override func shutdown(completion: @escaping @MainActor () -> Void = {}) {
        endDosiTalk()
        resetActivity()
        super.shutdown(completion: completion)
    }

    override func resetStores(userId: String?) {
        if account.userId != nil {
            endDosiTalk()
        }
        projectScreens.removeAll()
        super.resetStores(userId: userId)
        visits.reset()
        resetShares()
        dosiDevice = nil
    }

    override func accountChanged(from before: (userId: String?, epoch: UInt64)?, by event: RuntimeEvent) {
        if event.type != "system.ready" {
            reportActivity()
        }
        if let before = before?.userId, before != event.accountUserId {
            push.opened = nil
            push.forgetDelivered()
        }
    }

    override func becameReady(_: RuntimeEvent) {
        reportActivity()
        visits.reportVisible()
    }

    override func authChanged(_ event: RuntimeEvent, from _: SignInStage) {
        switch event.type {
        case "auth.ready":
            checkDosiTalkAccess()
            resolveShares()
        case "auth.required":
            push.opened = nil
            endDosiTalk()
            resolveShares()
        default:
            break
        }
    }

    override func dispatch(_ event: RuntimeEvent) throws {
        try super.dispatch(event)
        switch event.type {
        case "devices.list", "devices.hosts":
            checkDosiTalkAccess()
        case "dosi.snapshot" where !dosiConnected:
            dosiTalk.end()
        case let type where type.hasPrefix("talk."):
            try dosiTalk.receive(event)
        default:
            break
        }
        joinOpened()
    }

    func open(join code: String) {
        push.opened = nil
        openedJoin = code
        joinOpened()
    }

    var talkGranted: Bool {
        talkWanted && !reviewingShares && sendingShare == nil && inFront && dosiTalk.available && dosiTalkComputer != nil
    }

    func wantTalk() {
        guard !reviewingShares, sendingShare == nil else { return }
        push.opened = nil
        talkWish?.cancel()
        talkWanted = true
        talkWish = Task { [weak self] in
            try? await Task.sleep(for: .seconds(20))
            guard !Task.isCancelled else { return }
            self?.talkWanted = false
        }
    }

    func endDosiTalk() {
        cancelTalkWish()
        dosiTalk.end()
    }

    private func cancelTalkWish() {
        talkWish?.cancel()
        talkWish = nil
        talkWanted = false
    }

    func talkAsWanted() {
        guard talkGranted else { return }
        cancelTalkWish()
        talkWithDosi()
    }

    private func joinOpened() {
        guard let code = openedJoin else { return }
        if account.joinDevice(scanned: code) || account.stage == .signedIn {
            openedJoin = nil
        }
    }
}
