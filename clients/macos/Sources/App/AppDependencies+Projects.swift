import Foundation
import KodosiBridge

extension AppDependencies {
    func openProject(_ project: ProjectEntry) {
        openProject(id: project.id)
    }

    func openProject(id: String) {
        workbench.selectedProjectId = id
        workbench.section = .projects
    }

    func respond(to invitation: ProjectInvitationEntry, accept: Bool) {
        commands.attempt { [self] in
            try await projects.respond(to: invitation, accept: accept)
            if accept {
                openProject(id: invitation.projectId)
            }
        }
    }

    func share(_ id: String, with projectId: String) -> Bool {
        guard let target = session(id), target.projectId != projectId else { return false }
        guard target.isOwner else {
            show(String(localized: "Only the owner of \(target.name) can share it with a project."))
            return false
        }
        commands.attempt { [self] in
            try await projects.attach(target.audience, to: projectId, current: session(id))
            openProject(id: projectId)
            workbench.workspace(of: projectId).shownSection = 0
            opener.open(id, inProject: projectId)
        }
        return true
    }

    func removeFromProject(_ target: RuntimeSession) async throws {
        try await projects.attach(target.audience, to: nil, current: session(target.id))
    }

    func repositoryChoices(for projectId: String) async throws -> RepositoryChoices {
        try await commands.request("repositories.list", ["projectId": .string(projectId)]).value("repositories")
    }

    func connectGitHub() {
        openSession(SessionStart(name: String(localized: "GitHub sign-in"), directory: settings.lastWorkingDir, command: "gh auth login"))
    }
}
