import Foundation
import KodosiBridge
import KodosiDesign

extension AppDependencies {
    func activity(of session: RuntimeSession) -> AgentMark.Activity {
        session.mark(rested: session.isConnected && workbench.stagedSessionIds.contains(session.id) ? .awake : .asleep)
    }

    func close(_ session: RuntimeSession) async {
        workbench.noteClosing(session.id)
        do {
            try await sessions.mutate("session.close", session: session)
        } catch {
            workbench.cancelClosing(session.id)
            commands.report(error)
        }
    }

    func close(_ sessions: [RuntimeSession]) {
        for session in sessions {
            Task { await close(session) }
        }
    }
}

extension AppDependencies {
    func respond(to invitation: ProjectInvitationEntry, accept: Bool) {
        commands.attempt { [self] in
            try await projects.respond(to: invitation, accept: accept)
            if accept {
                openProject(id: invitation.projectId)
            }
        }
    }
}
