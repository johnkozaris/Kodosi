import AppKit
import Foundation

// Every view that reads the model reads what it inherits.
@_exported import KodosiApp
import KodosiBridge
import KodosiDesign
import KodosiLinks
import KodosiTerminalSessions
import Observation

@Observable
final class AppDependencies: AppCore {
    let storageBootstrap: RuntimeStorageBootstrap
    let settings: DesktopSettings
    let workbench: WorkbenchState
    let launcher: LauncherState
    let dosiDictation: ChatTalk
    let listener: CallListener
    var inviteRequested: ContinuousClock.Instant?
    var inviteCopies = 0
    @ObservationIgnored var projectWorkspaces: [String: ProjectWorkspace] = [:]
    var reportedVisible: VisibleReport?
    @ObservationIgnored var dosiCanvasViewed: String?
    var systemDark = false
    var themePreference = ThemePreference.defaultValue
    @ObservationIgnored var reportedLook: TerminalLook?
    @ObservationIgnored var appearanceWatch: NSKeyValueObservation?
    @ObservationIgnored var defaultsWatch: any NSObjectProtocol?
    var restoreAsked = false
    var hostForeground = false
    var isFront: () -> Bool = { NSApp?.isActive == true }
    var windowShown: () -> Bool = { AppWindow.main.window?.occlusionState.contains(.visible) == true }
    var notesFront = false {
        didSet {
            guard notesFront != oldValue else { return }
            reportVisible()
            projects.markShownRead()
        }
    }

    var question: AppWindow?
    var dosiTouches: [String: DosiTouch] = [:]
    var dosiTouched: Set<String> = []
    var signInPresented = false
    var openExternalURL: (URL) -> Void = { ExternalOpen.open($0) }
    var bringToFront: () -> Void = { AppWindow.main.bringToFront() }
    var askAttention: () -> Void = { _ = NSApp.requestUserAttention(.informationalRequest) }
    var copyText: (String) -> Void = { text in
        NSPasteboard.general.clearContents()
        NSPasteboard.general.setString(text, forType: .string)
    }

    var openedSignInPage: URL?
    private var noticeError: (message: String, epoch: UInt64?)?
    var errorMessage: String? {
        get { noticeError?.message }
        set { noticeError = newValue.map { ($0, accountKnown ? accountEpoch : nil) } }
    }

    func discardError(from epoch: UInt64) {
        if noticeError?.epoch == epoch {
            noticeError = nil
        }
    }

    var doneMessage: String?
    let updater: AppUpdater
    var restartStops = 0
    var commandLink: String?
    var pendingDeepLink: DeepLinkDestination? {
        didSet { consumeDeepLink() }
    }

    @ObservationIgnored var notified: (session: String, until: ContinuousClock.Instant)?
    @ObservationIgnored var openMainWindow: () -> Void = {}
    @ObservationIgnored var showNotesWindow: () -> Void = {}
    @ObservationIgnored var closeNotesWindow: () -> Void = {}

    @ObservationIgnored private(set) lazy var dosiPlace = DosiPlace(
        dosi: dosi,
        terminal: { [weak self] in self?.terminal(named: $0) },
        project: { [weak self] in self?.project(named: $0) },
        sessions: { [weak self] in self?.listedSessions ?? [] },
        projects: { [weak self] in self?.projects.entries ?? [] },
        open: { [weak self] in self?.open($0) },
        show: { [weak self] session, item in
            self?.canvas.open(item, in: session)
            self?.workbench.showDosiCanvas(on: session.hostDeviceId)
        },
        send: { [weak self] in self?.sendToDosi($0) },
        canSend: { [weak self] in self?.canAskDosi == true },
        openSettings: { [weak self] in self?.workbench.showDosiSettings() },
    )
    @ObservationIgnored private var outdatedHostRestarted = false
    /// The earlier host refused to stop although it runs no session. It records a meeting, for example.
    @ObservationIgnored private var outdatedHostBusy = false
    private struct DeferredSelection {
        let id: String
        let project: String?
        let picks: Int
        let section: WorkbenchState.Section
        let selectedProject: String?
    }

    @ObservationIgnored private var deferredSelection: DeferredSelection?
    @ObservationIgnored private(set) var activationTasks: [String: Task<Void, Never>] = [:]
    let sessionNotifications: SessionNotifications
    let presence: PresenceReporter
    let typeAhead = TerminalTypeAhead()
    var shortcutMonitor: Any?
    var shortcutRecorder: ((NSEvent) -> Bool)?

    init(defaults: UserDefaults, storageBootstrap: RuntimeStorageBootstrap,
         notificationDriver: any DesktopNotificationDriving = SystemNotificationDriver(),
         presenceSource: PresenceSource = .system,
         updateDriver: any AppUpdateDriver = NoopUpdateDriver(),
         dosiDictation: ChatTalk = ChatTalk())
    {
        sessionNotifications = SessionNotifications(driver: notificationDriver)
        self.storageBootstrap = storageBootstrap
        let settings = DesktopSettings(defaults: defaults)
        self.settings = settings
        let commands = CommandSink()
        let runtime = RuntimeHandle()
        let sessions = SessionStore(
            commands: commands, runtime: runtime,
            style: { KodosiTerminalStyle.make(settings: settings.terminalSettings, look: $0) }, beep: { NSSound.beep() },
        )
        let dosi = DosiStore(commands: commands)
        let presence = PresenceReporter(source: presenceSource) { state in
            CommandSink.didAcceptSynchronously(commands.send("app.presence", ["state": .string(state.rawValue)]))
        }
        self.presence = presence
        workbench = WorkbenchState(defaults: defaults, canvas: sessions.canvas)
        self.dosiDictation = dosiDictation
        let listener = CallListener(commands: commands, folder: storageBootstrap.root.appending(path: "listen-models"), defaults: defaults)
        self.listener = listener
        updater = AppUpdater(driver: updateDriver) {
            presence.quietForRestart && !listener.busy && !listener.recordingOnHost && !dosi.workingHere
                && NSApp?.modalWindow == nil && NSApp?.windows.contains(where: { $0.attachedSheet != nil }) != true
        }
        launcher = LauncherState(commands: commands)
        super.init(commands: commands, runtime: runtime, sessions: sessions, dosi: dosi, browser: "system")
        sessions.changed = { [weak self] before in self?.indexSessions(from: before) }
        sessions.settled = { [weak self] before in self?.sessionsSettled(from: before) }
        listener.failed = { [weak self] message in self?.errorMessage = message }
        listener.started = { [weak self] target in
            guard let self else { return }
            if let target {
                if frontSessionId == target.sessionId { showCanvas(target.sessionId) }
            } else {
                workbench.showDosiCanvas(on: dosi.canvases.first { $0.kind == .local }?.hostDeviceId)
            }
        }
    }

    override var inFront: Bool { isFront() && !notesFront }

    override func show(_ message: String) {
        errorMessage = message
    }

    override func start() {
        guard !runtime.active else { return }
        startShortcuts()
        super.start()
    }

    override func finishStart(_ outcome: RuntimeHandle.StartOutcome) {
        switch outcome {
        case .started:
            if !storageBootstrap.isIsolated {
                sessionNotifications.activate()
            }
        case .incompatibleRuntime:
            super.finishStart(outcome)
        case let .failed(failure):
            resolveStartFailure(failure)
        }
    }

    private func resolveStartFailure(_ failure: RuntimeStartFailure?) {
        guard let failure, failure.code == .hostOutdated else { return fail(failure) }
        stop(in: .hostOutdated(failure))
        outdatedHostBusy = outdatedHostBusy && failure.hostTerminals == 0
        if outdatedHostBusy {
            errorMessage = String(localized: "The earlier Kodosi did not stop.")
        }
        if failure.restartsWithoutAsking, !outdatedHostRestarted {
            outdatedHostRestarted = true
            restartOutdatedHost()
        }
    }

    func restartOutdatedHost() {
        guard case let .hostOutdated(failure) = phase else { return }
        errorMessage = nil
        phase = .launching
        // Only the explicit “end its sessions” action, or a request after a refusal, may force a stop.
        let force = failure.hostTerminals > 0 || outdatedHostBusy
        outdatedHostBusy = false
        Task { [weak self] in
            let result = await HostStopResult.stopHost(force: force)
            guard let self else { return }
            switch result {
            case .accepted, .unreachable:
                retry()
            case .refused where !force:
                // Refresh the warning if a session opened since the handshake.
                outdatedHostBusy = true
                retry()
            case .refused:
                errorMessage = String(localized: "The earlier Kodosi did not stop.")
                stop(in: .hostOutdated(failure))
            case .failed:
                errorMessage = String(localized: "Kodosi could not reach the earlier Kodosi.")
                stop(in: .hostOutdated(failure))
            }
        }
    }

    override func retry() {
        errorMessage = nil
        super.retry()
    }

    override func resetStores(userId: String?) {
        deferredSelection = nil
        activationTasks.values.forEach { $0.cancel() }
        activationTasks.removeAll()
        typeAhead.drop()
        inviteRequested = nil
        projectWorkspaces.removeAll()
        dosiDictation.end(keepingWords: false)
        listener.follow(nil)
        listener.drop()
        dosiTouches.removeAll()
        dosiTouched.removeAll()
        super.resetStores(userId: userId)
        reportedVisible = nil
        dosiCanvasViewed = nil
    }

    override func shutdown(completion: @escaping @MainActor () -> Void = {}) {
        updater.quiet = false
        signInPresented = false
        sessionNotifications.clear()
        presence.disconnected()
        reportedLook = nil
        restoreAsked = false
        super.shutdown(completion: completion)
    }

    override func accountChanged(from before: (userId: String?, epoch: UInt64)?, by event: RuntimeEvent) {
        if let before {
            discardError(from: before.epoch)
        }
        if event.type == "system.ready" {
            restoreAsked = false
        }
        sessionNotifications.reconcile(sessions: [], accountEpoch: accountEpoch)
        workbench.switchAccount(account.userId)
    }

    override func becameReady(_ event: RuntimeEvent) throws {
        let awaySeconds: UInt64 = try event.value("awaySeconds")
        updater.quiet = false
        hostForeground = event.string("host") == "foreground"
        presence.connected(awaySeconds: TimeInterval(awaySeconds))
        reportedLook = nil
        reportLook()
        reportedVisible = nil
        reportVisible()
        dosiCanvasViewed = nil
        viewDosiCanvas()
    }

    override func authChanged(_ event: RuntimeEvent, from stage: SignInStage) {
        switch event.type {
        case "auth.ready":
            askRestore()
            leaveWhatNeedsAccount()
            if !account.localDeviceEnrolled, stage.isPending {
                signInPresented = true
            }
            consumeDeepLink()
        case "auth.required", "auth.restoring":
            askRestore()
        case "auth.deletion_pending":
            if let page = account.deletionPage {
                openExternalURL(page)
                account.closeDeletionPage()
            }
        case "auth.browser":
            if signInPresented, let url = account.signInPage, openedSignInPage != url {
                openedSignInPage = url
                openExternalURL(url)
            }
        case "auth.finalizing":
            if case .awaitingBrowser = stage {
                bringToFront()
            }
        default: break
        }
    }

    override func showsError(_ event: RuntimeEvent, absorbed: Bool, from stage: SignInStage) -> Bool {
        if event.string("operation") == "meeting.heard" { listener.stop(incomplete: true) }
        let inItsSheet = absorbed
            && ["devices.link.offer", "devices.link.check", "devices.link.approve"].contains(event.string("operation"))
        return !inItsSheet && (!signInPresented || account.stage == stage)
    }

    override func dispatch(_ event: RuntimeEvent) throws {
        guard !receiveAsked(event) else { return }
        let conversation = dosi.snapshot?.conversation?.id
        try super.dispatch(event)
        try follow(event, conversation: conversation)
    }

    func session(_ id: String) -> RuntimeSession? {
        workbench.session(id)
    }

    var listedSessions: [RuntimeSession] {
        sessions.entries.filter { !$0.hidden && $0.status != .closing }
    }

    func projectSessions(_ projectId: String) -> [RuntimeSession] {
        sessions.entries.filter { $0.projectId == projectId && $0.status != .closing }
    }

    override func refresh() {
        Task { await launcher.refresh(force: true) }
        super.refresh()
    }

    @discardableResult
    func activateSession(_ id: String, inProject projectId: String? = nil, picked: Bool = true) -> Bool {
        deferredSelection = nil
        guard workbench.hasRoom(for: id) else {
            errorMessage = stageFullMessage
            return false
        }
        if let current = session(id) {
            guard current.canOpen else {
                errorMessage = String(localized: "This session is not available. Check that its computer is on.")
                return false
            }
            stage(id, inProject: projectId, picked: picked)
            if current.kind == .remote { openRemote(id) }
        } else if account.userId != nil {
            workbench.stopWriting()
            // Multiple connections can finish in any order. Only the last choice owns selection.
            deferredSelection = DeferredSelection(id: id, project: projectId, picks: workbench.picks,
                                                  section: workbench.section, selectedProject: workbench.selectedProjectId)
            openRemote(id)
        }
        return workbench.stagedSessionIds.contains(id)
    }

    private func stage(_ id: String, inProject projectId: String?, picked: Bool) {
        if let leaving = workbench.showSession(id, inProject: projectId, picked: picked) {
            release(leaving)
        }
        if let projectId, workbench.stagedSessionIds.contains(id) {
            projectWorkspace(projectId).selectedTerminal = id
        }
        reportVisible()
    }

    var stageFullMessage: String {
        String(localized: "\(workbench.stagedSessionIds.count) sessions are open. Minimize one to open another.")
    }

    func dismissSession(_ id: String) {
        workbench.dismissSession(id)
        release(id)
    }

    func release(_ id: String) {
        if deferredSelection?.id == id { deferredSelection = nil }
        activationTasks.removeValue(forKey: id)?.cancel()
        sessions.focus.releaseSession(sessionId: id)
        sessions.live.releaseSession(for: id)
        if session(id)?.kind == .remote {
            sessions.disconnect(id)
        }
    }

    var selectedLocalDirectory: String? {
        workbench.selectedSessionId.flatMap(session)?.localDirectory
    }

    func openLauncher(projectId: String? = nil) {
        let onHome = workbench.section == .sessions && !workbench.stagedSessionIds.contains { session($0) != nil }
        if onHome, projectId == nil {
            workbench.launcherFocus += 1
        } else {
            workbench.overlay = .launcher(LauncherRequest(projectId: projectId))
        }
    }

    func openSession(in directory: String, computer: String? = nil, like: String? = nil) {
        Task { [weak self] in
            do {
                try await self?.createSession(directory: directory, computer: computer, like: like)
            } catch {
                self?.show(error)
            }
        }
    }

    override func launcher(for computer: String?) -> LauncherState {
        guard let computer else { return launcher }
        return super.launcher(for: computer)
    }

    override func launcher(of session: RuntimeSession) -> LauncherState? {
        session.kind == .local ? launcher : super.launcher(of: session)
    }

    @discardableResult
    func createSession(
        name: String? = nil, directory: String?, computer: String? = nil, projectId: String? = nil,
        resume: ProviderConversationIdentity? = nil, branch: String? = nil, command: String? = nil,
        agent: AgentStart? = nil, like: String? = nil, prompt: String? = nil, activate: Bool = true,
    ) async throws -> String? {
        let name = name?.trimmingCharacters(in: .whitespacesAndNewlines)
        if let name, !ProductInput.validName(name) {
            throw RuntimeError.operation(String(localized: "Use a shorter name."))
        }
        if let projectId {
            projectWorkspace(projectId).shownSection = 0
        }
        var fields = SessionStart(
            name: name, directory: directory, computer: computer, projectId: projectId, command: command, agent: agent, like: like,
            prompt: prompt, branch: branch, worktrees: branch == nil ? nil : settings.branchFolder,
            size: startSize(computer: computer, projectId: projectId),
        ).fields
        if let resume {
            fields["resume"] = .object(["provider": .string(resume.provider.rawValue), "nativeConversationId": .string(resume.nativeConversationId)])
        }
        let created = try await commands.request("session.create", fields)
        if computer == nil {
            settings.lastWorkingDir = directory
            settings.save()
        }
        guard let id = created.string("sessionId") else { return nil }
        if activate { activateSession(id, inProject: projectId) }
        return id
    }

    func openProject(_ project: ProjectEntry) {
        openProject(id: project.id)
    }

    func openProject(id: String) {
        workbench.selectedProjectId = id
        workbench.section = .projects
    }

    isolated deinit {
        if let shortcutMonitor {
            NSEvent.removeMonitor(shortcutMonitor)
        }
        appearanceWatch?.invalidate()
        if let defaultsWatch {
            NotificationCenter.default.removeObserver(defaultsWatch)
        }
    }
}

extension AppDependencies {
    func hostSystem(_ deviceId: String?) -> ComputerPower.System? {
        guard let deviceId, deviceId != account.selfDeviceId else { return .mac }
        return power.system(of: deviceId)
    }

    func openStaged(_ id: String) {
        guard let current = session(id) else { return }
        if let replaced = current.restoredFrom {
            for workspace in projectWorkspaces.values where workspace.selectedTerminal == replaced {
                workspace.selectedTerminal = id
            }
        }
        guard current.kind == .remote, current.canOpen else { return }
        openRemote(id)
    }

    private func openRemote(_ id: String) {
        guard activationTasks[id] == nil else { return }
        let epoch = accountEpoch
        activationTasks[id] = Task { [weak self] in
            guard let self, !Task.isCancelled, accountEpoch == epoch else { return }
            let failure: String?
            do {
                try await sessions.open(id)
                failure = nil
            } catch {
                failure = error.localizedDescription
            }
            guard !Task.isCancelled, accountEpoch == epoch else { return }
            activationTasks.removeValue(forKey: id)
            if let choice = deferredSelection, choice.id == id {
                deferredSelection = nil
                if workbench.picks == choice.picks, workbench.section == choice.section,
                   workbench.selectedProjectId == choice.selectedProject
                {
                    if let failure {
                        errorMessage = failure
                    } else if session(id)?.canOpen == true {
                        stage(id, inProject: choice.project, picked: false)
                    }
                }
            }
            if !workbench.stagedSessionIds.contains(id) {
                sessions.disconnect(id)
            }
        }
    }
}
