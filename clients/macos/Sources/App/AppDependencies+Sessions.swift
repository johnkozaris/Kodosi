import Foundation
import KodosiBridge
import KodosiDesign

extension AppDependencies {
    func activity(of session: RuntimeSession) -> AgentMark.Activity {
        session.mark(rested: session.isConnected && stage.staged.contains(session.id) ? .awake : .asleep)
    }

    func hostSystem(_ deviceId: String?) -> ComputerPower.System? {
        guard let deviceId, deviceId != account.selfDeviceId else { return .mac }
        return power.system(of: deviceId)
    }

    func close(_ session: RuntimeSession) async {
        stage.noteClosing(session.id)
        do {
            try await sessions.mutate("session.close", session: session)
        } catch {
            stage.cancelClosing(session.id)
            commands.report(error)
        }
    }

    func close(_ sessions: [RuntimeSession]) {
        for session in sessions {
            Task { await close(session) }
        }
    }

    /// Puts a session where another one is on the stage.
    func place(_ id: String, at target: String) -> Bool {
        guard id != target, stage.staged.contains(target), stage.staged.contains(id) || opener.open(id) else { return false }
        stage.move(id, to: target)
        return true
    }
}
