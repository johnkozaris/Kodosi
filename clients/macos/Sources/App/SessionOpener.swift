import Foundation
import KodosiApp
import KodosiBridge
import KodosiTerminalSessions

/// Brings sessions to the stage. The one of another computer opens first.
final class SessionOpener {
    /// A session that is in no list yet. It comes to the stage when it is open, unless the person went on.
    private struct Awaited {
        let id: String
        let project: String?
        let picks: Int
        let section: WorkbenchState.Section
        let selectedProject: String?
    }

    private let workbench: WorkbenchState
    private let sessions: SessionStore
    private let keys: HeldKeys
    private let commands: CommandSink
    private var awaited: Awaited?
    private(set) var opening: [String: Task<Void, Never>] = [:]

    init(workbench: WorkbenchState, sessions: SessionStore, keys: HeldKeys, commands: CommandSink) {
        self.workbench = workbench
        self.sessions = sessions
        self.keys = keys
        self.commands = commands
    }

    private var stage: StageState { workbench.stage }

    func hasRoom(for id: String) -> Bool {
        if stage.hasRoom(for: id) { return true }
        commands.onFailure(String(localized: "\(stage.staged.count) sessions are open. Minimize one to open another."))
        return false
    }

    /// True when the session is on the stage now.
    @discardableResult
    func open(_ id: String, inProject project: String? = nil, picked: Bool = true) -> Bool {
        awaited = nil
        guard hasRoom(for: id) else { return false }
        guard let session = sessions.session(id) else {
            workbench.keyboard.stopWriting()
            keys.hold(for: id, .moved)
            awaited = Awaited(id: id, project: project, picks: stage.picks, section: workbench.section, selectedProject: workbench.selectedProjectId)
            connect(id)
            return stage.staged.contains(id)
        }
        guard session.canOpen else {
            commands.onFailure(String(localized: "This session is not available. Check that its computer is on."))
            return false
        }
        workbench.showSession(id, inProject: project, picked: picked)
        if session.kind == .remote { connect(id) }
        return stage.staged.contains(id)
    }

    /// The stage follows the list of sessions. Those that come back to it open again.
    func followSessions() {
        for id in workbench.followSessions() {
            if let session = sessions.session(id), session.kind == .remote, session.canOpen { connect(id) }
        }
    }

    /// Ends what this app has of a session that left the stage.
    func release(_ id: String) {
        if awaited?.id == id { awaited = nil }
        opening.removeValue(forKey: id)?.cancel()
        sessions.live.release(id)
        if sessions.session(id)?.kind == .remote { sessions.disconnect(id) }
    }

    func reset() {
        awaited = nil
        opening.values.forEach { $0.cancel() }
        opening.removeAll()
    }

    private func connect(_ id: String) {
        guard opening[id] == nil else { return }
        opening[id] = Task { [weak self] in
            guard let self, !Task.isCancelled else { return }
            var failure: any Error?
            do {
                try await sessions.open(id)
            } catch {
                failure = error
            }
            guard !Task.isCancelled else { return }
            opening.removeValue(forKey: id)
            if let awaited, awaited.id == id { bring(awaited, failure) }
            if !stage.staged.contains(id) { sessions.disconnect(id) }
        }
    }

    /// Sessions open in any order. Only the last choice comes to the stage.
    private func bring(_ awaited: Awaited, _ failure: any Error?) {
        self.awaited = nil
        guard stage.picks == awaited.picks, workbench.section == awaited.section, workbench.selectedProjectId == awaited.selectedProject
        else { return }
        if let failure {
            commands.report(failure)
        } else if sessions.session(awaited.id)?.canOpen == true {
            workbench.showSession(awaited.id, inProject: awaited.project, picked: false)
        }
    }
}
