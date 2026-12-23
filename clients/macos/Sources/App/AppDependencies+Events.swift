import Foundation
import KodosiBridge
import KodosiDesign
import KodosiTerminalSessions

extension AppDependencies {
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
        case "dosi.item":
            try dosiTouches.follow(event.value("item"), session: terminal(named:))
        case "dosi.snapshot" where conversation != dosi.snapshot?.conversation?.id:
            dosiDictation.end(keepingWords: false)
        case "dosi.status":
            followDosi()
        case let type where type.hasPrefix("devices."):
            leaveWhatNeedsAccount()
        case let type where type.hasPrefix("meeting."):
            try receiveMeeting(event)
        default:
            break
        }
    }

    private func followDosi() {
        if !dosi.status.takesMessages {
            dosiDictation.end()
        }
        guard !dosi.status.on else { return }
        workbench.sidebar.dosiOpen = false
        if listener.busy, listener.target == nil { listener.drop() }
    }

    func leaveWhatNeedsAccount() {
        guard !account.isReady else { return }
        if workbench.selectedProjectId != nil {
            workbench.selectedProjectId = nil
        }
    }

    func askRestore() {
        guard !restoreAsked else { return }
        restoreAsked = true
        commands.request("session.restore") { [weak self] result in
            guard let self, restoreAsked, case let .failure(error) = result else { return }
            restoreAsked = false
            if !RuntimeError.gaveUp(error) { commands.report(error) }
        }
    }

    func groupUnreads(from before: [RuntimeSession]) {
        guard stage.groupUnreads else { return }
        let unseen = sessions.entries.unseenIds
        if unseen != before.unseenIds {
            stage.updateUnreads(unseen, viewing: inFront && !showsDosiCanvas ? frontSessionId : nil)
        }
    }

    func sessionsSettled() {
        let received = sessions.entries
        if listener.busy, let target = listener.target, session(target.sessionId).flatMap(MeetingTarget.init) != target {
            listener.drop()
        }
        sessionNotifications.reconcile(sessions: received, accountEpoch: accountEpoch)
        received.forEach(sessionNotifications.withdrawEnded)
        opener.followSessions()
        openAsked()
    }
}
