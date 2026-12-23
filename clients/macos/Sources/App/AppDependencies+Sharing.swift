import Foundation
import KodosiBridge

extension AppDependencies {
    func removeFromProject(_ target: RuntimeSession) async throws {
        try await projects.attach(target.audience, to: nil, current: session(target.id))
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
            projectWorkspace(projectId).shownSection = 0
            activateSession(id, inProject: projectId)
        }
        return true
    }

    func place(_ id: String, at target: String) -> Bool {
        guard id != target, stage.staged.contains(target) else { return false }
        if !stage.staged.contains(id) {
            activateSession(id)
        }
        guard stage.staged.contains(id) else { return false }
        stage.move(id, to: target)
        return true
    }
}
