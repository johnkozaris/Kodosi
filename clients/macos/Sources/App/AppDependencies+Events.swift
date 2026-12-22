import AppKit
import Foundation
import KodosiBridge
import KodosiDesign
import KodosiTerminalSessions

struct VisibleReport: Equatable {
    var sessionIds: [String]
    var watching: Bool
    var onScreen: Bool
}

extension AppDependencies {
    func consumeDeepLink() {
        guard let link = pendingDeepLink, session(link.sessionId) != nil || (account.userId != nil && !account.stage.isPending) else { return }
        pendingDeepLink = nil
        activateSession(link.sessionId)
    }

    /// Takes the events that only this app follows.
    func receiveAsked(_ event: RuntimeEvent) -> Bool {
        switch event.type {
        case "session.show":
            guard let id = event.string("sessionId") else { return true }
            showAsked()
            workbench.section = .sessions
            activateSession(id, picked: false)
        case "project.show":
            guard let id = event.string("projectId") else { return true }
            showAsked()
            openProject(id: id)
        case "session.notice":
            errorMessage = event.string("message")
        case "term.attention", "term.notification":
            receiveCue(event)
        default:
            return false
        }
        return true
    }

    /// What the Mac does once the shared stores took an event.
    func follow(_ event: RuntimeEvent, conversation: String?) throws {
        switch event.type {
        case "system.updateRequired":
            updater.checkInBackground()
        case "system.restart":
            let stops: Int = try event.value("stops")
            let quiet: Bool = try event.value("quiet")
            restartStops = stops
            updater.quiet = quiet && stops == 0 && !hostForeground
        case "friends.result":
            copyRequestedInvite(event)
        case "dosi.item":
            try touch(by: event.value("item"))
        case "dosi.snapshot":
            if conversation != dosi.snapshot?.conversation?.id {
                dosiDictation.end(keepingWords: false)
            } else if !canAskDosi {
                dosiDictation.end()
            }
            workbench.dosiOn = dosi.state != .off
            if dosi.state == .off, listener.busy, listener.target == nil { listener.drop() }
        case let type where type.hasPrefix("devices."):
            leaveWhatNeedsAccount()
        case let type where type.hasPrefix("project"):
            if let selected = workbench.selectedProjectId, projects.departed.contains(selected) {
                workbench.selectedProjectId = nil
            }
        case let type where type.hasPrefix("meeting."):
            try receiveMeeting(event)
        default:
            break
        }
    }

    func leaveWhatNeedsAccount() {
        guard !account.isReady else { return }
        if workbench.selectedProjectId != nil {
            workbench.selectedProjectId = nil
        }
    }

    private func copyRequestedInvite(_ event: RuntimeEvent) {
        guard event.string("operation") == "friends.invite", let text = event.string("text"), let requested = inviteRequested,
              requested.duration(to: .now) < .seconds(15) else { return }
        inviteRequested = nil
        copyText(text)
        inviteCopies += 1
    }

    private func receiveCue(_ event: RuntimeEvent) {
        guard let cue = event.string("cue").flatMap(SessionNotifications.Cue.init),
              let current = event.string("sessionId").flatMap(session) else { return }
        if event.type == "term.attention" {
            sessionNotifications.alert(current.alert, session: current, cue: cue)
        } else if current.kind == .local, current.incarnationId == event.string("runtimeIncarnationId") {
            sessionNotifications.post(heading: event.string("title"), body: event.string("body"), session: current, cue: cue)
        }
    }

    func showWindow() {
        openMainWindow()
        bringToFront()
    }

    private func showAsked() {
        if inFront {
            showWindow()
        } else {
            askAttention()
        }
    }

    func openNotification(of session: String) {
        workbench.closeOverlays()
        workbench.section = .sessions
        notified = (session, .now + .seconds(30))
        showNotifiedSession()
    }

    private func showNotifiedSession() {
        guard let notified else { return }
        guard ContinuousClock.now < notified.until else {
            self.notified = nil
            return
        }
        guard let target = sessions.entries.notificationTarget(notified.session) else { return }
        self.notified = nil
        activateSession(target.id)
        if canvasOpen(target.id) {
            canvas.use(target)
        }
    }

    func askRestore() {
        guard !restoreAsked else { return }
        restoreAsked = true
        commands.request("session.restore") { [weak self] result in
            guard let self, restoreAsked, case let .failure(error) = result else { return }
            restoreAsked = false
            if error as? RuntimeError != .accountChanged, error as? RuntimeError != .timedOut {
                show(error)
            }
        }
    }

    func indexSessions(from before: [RuntimeSession]) {
        workbench.index(sessions.entries)
        guard workbench.groupUnreads else { return }
        let unseen = sessions.entries.unseenIds
        if unseen != before.unseenIds {
            workbench.updateUnreads(unseen, viewing: inFront && !showsDosiCanvas ? frontSessionId : nil)
        }
    }

    func sessionsSettled(from before: [RuntimeSession]) {
        let received = sessions.entries
        if listener.busy, let target = listener.target, session(target.sessionId).flatMap(MeetingTarget.init) != target {
            listener.drop()
        }
        sessionNotifications.reconcile(sessions: received, accountEpoch: accountEpoch)
        received.forEach(sessionNotifications.withdrawEnded)
        let shown = Set(before.lazy.filter { !$0.hidden }.map(\.id))
        for value in received where value.hidden && shown.contains(value.id) {
            dismissSession(value.id)
        }
        let restored = workbench.reconcile(received)
        reportVisible()
        restored.forEach(openStaged)
        followCanvas()
        consumeDeepLink()
        showNotifiedSession()
    }

    func reportVisible() {
        let report = VisibleReport(sessionIds: shownSessionIds, watching: inFront, onScreen: windowShown())
        guard accountKnown, report != reportedVisible, commands.transport != nil else { return }
        reportedVisible = report
        commands.perform("session.visible", [
            "sessionIds": .array(report.sessionIds.map(JSONValue.string)), "watching": .bool(report.watching),
            "onScreen": .bool(report.onScreen),
        ])
    }

    var shownSessionIds: [String] {
        guard windowShown() else { return [] }
        return (sessions.entries.map(\.id).filter(isShown) + [viewedDosiCanvas].compactMap(\.self)).sorted()
    }

    var frontSessionId: String? {
        guard windowShown() else { return nil }
        let staged = workbench.stagedSessionIds
        switch workbench.section {
        case .sessions:
            if let focused = workbench.focusedSessionId {
                return staged.contains(focused) ? focused : nil
            }
            if let selected = workbench.selectedSessionId, staged.contains(selected) {
                return selected
            }
            return staged.count == 1 ? staged.first : nil
        case .projects:
            return staged.first(where: isShown)
        case .people, .settings:
            return nil
        }
    }

    func followCanvas() {
        guard let id = frontSessionId, let session = session(id) else { return }
        if canvas.follow(session, open: canvasOpen(id), opens: settings.opensCanvas).revealed {
            showCanvas(id)
        }
    }

    func openCanvas(_ shown: CanvasShown, of session: RuntimeSession) {
        canvas.open(shown, in: session)
        showCanvas(session.id)
    }

    private func canvasOpen(_ id: String) -> Bool {
        guard session(id) != nil else { return false }
        switch workbench.section {
        case .sessions: return workbench.canvasSessionId == id
        case .projects: return workbench.selectedProjectId.flatMap { projectWorkspaces[$0] }?.showsCanvas == true
        case .people, .settings: return false
        }
    }

    func showCanvas(_ id: String) {
        switch workbench.section {
        case .sessions:
            workbench.showCanvas(id)
        case .projects:
            workbench.selectedProjectId.flatMap { projectWorkspaces[$0] }?.showsCanvas = true
        case .people, .settings:
            break
        }
    }

    func isShown(_ id: String) -> Bool {
        guard workbench.stagedSessionIds.contains(id) else { return false }
        switch workbench.section {
        case .sessions: return workbench.focusedSessionId == nil || workbench.focusedSessionId == id
        case .projects:
            guard let project = workbench.selectedProjectId, session(id)?.projectId == project, let workspace = projectWorkspaces[project] else {
                return false
            }
            return workspace.shownSection == 0 && workspace.selectedTerminal == id
        case .people, .settings: return false
        }
    }

    func reconcileTerminals() {
        sessions.live.reconcile(with: sessions.entries)
    }
}
