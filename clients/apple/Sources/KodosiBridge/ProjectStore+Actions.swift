import Foundation

public extension ProjectStore {
    func post(in projectId: String) {
        let state = view(projectId)
        guard state.canPost, let userId else { return }
        let draft = state.message
        let text = draft.trimmingCharacters(in: .whitespacesAndNewlines)
        guard !text.isEmpty else { return }
        let id = UUIDv7.generate()
        state.pendingPost = ProjectMessage(
            id: id, position: 0, authorId: userId, authorName: member(userId, in: projectId)?.personName ?? userId,
            agent: nil, terminalId: nil, text: text, deleted: false, createdAt: Date.now.ISO8601Format(),
        )
        state.message = ""
        state.failure = nil
        state.followsLatest = true
        commands.request("project.act", [
            "requestId": .string(id), "projectId": .string(projectId), "action": .object(ProjectAction.post(text)),
        ]) { [weak state] result in
            guard let state, state.pendingPost?.id == id else { return }
            switch result {
            case .success:
                state.confirmPost(id)
            case let .failure(error):
                state.pendingPost = nil
                if state.message.isEmpty {
                    state.message = draft
                    state.failure = error.localizedDescription
                } else {
                    state.returnedPost = (draft, error.localizedDescription)
                }
            }
        }
    }

    func createTask(_ draft: ProjectTaskDraft, in projectId: String) async throws {
        guard draft.canCreate else { return }
        try await act(projectId, ProjectAction.createTask(draft))
    }

    func makeTask(from message: ProjectMessage, in projectId: String) async throws {
        try await act(projectId, ProjectAction.createTask(from: message))
    }

    func delete(_ message: ProjectMessage, in projectId: String) async throws {
        try await act(projectId, ProjectAction.deleteMessage(message.id))
    }

    func clearConversation(_ projectId: String) async throws {
        try await act(projectId, ProjectAction.clearConversation)
    }

    func update(_ task: ProjectTask, in projectId: String, change: ProjectTaskChange, note: String? = nil) async throws {
        let state = view(projectId)
        try await act(projectId, ProjectAction.updateTask(task.id, change: change, note: note))
        if let note, state.notes[task.id] == note {
            state.notes[task.id] = nil
        }
    }

    func addRepository(_ address: String, to projectId: String) async throws {
        guard !address.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty else { return }
        try await act(projectId, ProjectAction.addRepository(address))
    }

    func loadIssues(_ repositoryId: String, in projectId: String) async {
        guard !Task.isCancelled, snapshots[projectId]?.repositories.contains(where: { $0.id == repositoryId }) == true else { return }
        let state = view(projectId)
        let request = UUID()
        var list = state.issues[repositoryId] ?? ProjectIssueList()
        list.failure = nil
        list.request = request
        state.issues[repositoryId] = list
        do {
            let reply = try await act(projectId, ProjectAction.issues(repositoryId))
            guard reply.string("repositoryId") == repositoryId else { throw RuntimeError.unavailable }
            list.entries = try reply.value("issues")
        } catch {
            if !(error is CancellationError) { list.failure = error.localizedDescription }
        }
        guard state.issues[repositoryId]?.request == request else { return }
        list.request = nil
        state.issues[repositoryId] = list
    }

    func importIssue(_ number: UInt64, from repositoryId: String, in projectId: String) async throws {
        try await act(projectId, ProjectAction.importIssue(repositoryId: repositoryId, number: number))
    }

    func create(name: String, inviting friends: [String]) async throws -> String {
        let name = name.trimmingCharacters(in: .whitespacesAndNewlines)
        guard ProductInput.validName(name) else {
            throw RuntimeError.operation(String(localized: "Use a shorter name.", bundle: .module))
        }
        let projectId = UUIDv7.generate()
        _ = try await commands.request("project.create", ["requestId": .string(projectId), "name": .string(name)])
        var missed = 0
        for friend in friends {
            do {
                try await invite(friend, to: projectId)
            } catch RuntimeError.declined {
                continue
            } catch {
                missed += 1
            }
        }
        if missed > 0 {
            notify(String(localized: "Some invitations did not go out. Invite them again from the project.", bundle: .module))
        }
        return projectId
    }

    func invite(_ userId: String, to projectId: String) async throws {
        _ = try await commands.request("project.invite", ["projectId": .string(projectId), "userId": .string(userId)])
    }

    func respond(to invitation: ProjectInvitationEntry, accept: Bool) async throws {
        let operation = accept ? "project.invitation.accept" : "project.invitation.reject"
        _ = try await commands.request(operation, ["invitationId": .string(invitation.id)])
    }

    func rename(_ projectId: String, to name: String) async throws {
        let name = name.trimmingCharacters(in: .whitespacesAndNewlines)
        guard !name.isEmpty, name != project(projectId)?.name else { return }
        guard ProductInput.validName(name) else {
            throw RuntimeError.operation(String(localized: "Use a shorter name.", bundle: .module))
        }
        _ = try await commands.request("project.rename", ["projectId": .string(projectId), "name": .string(name)])
    }

    func delete(_ projectId: String) async throws {
        _ = try await commands.request("project.delete", ["projectId": .string(projectId)])
    }

    func leave(_ projectId: String) async throws {
        _ = try await commands.request("project.leave", ["projectId": .string(projectId)])
    }

    func remove(_ member: ProjectMemberEntry, from projectId: String) async throws {
        _ = try await commands.request("project.removeMember", ["projectId": .string(projectId), "userId": .string(member.userId)])
    }

    func markUnread(_ projectId: String, _ unread: Bool) {
        if !unread {
            view(projectId).unread = 0
        }
        run { [commands] in
            _ = try await commands.request("project.unread", ["projectId": .string(projectId), "unread": .bool(unread)])
        }
    }

    func run(_ work: @escaping () async throws -> Void) {
        Task {
            do {
                try await work()
            } catch {
                report(error)
            }
        }
    }

    func report(_ error: any Error) {
        switch error {
        case is CancellationError, RuntimeError.declined: return
        default: notify(error.localizedDescription)
        }
    }
}
