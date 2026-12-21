import Foundation
import Observation

@MainActor
@Observable
public final class ProjectStore {
    public private(set) var entries: [ProjectEntry] = []
    public private(set) var invitations: [ProjectInvitationEntry] = []
    public private(set) var listTruncated = false
    public private(set) var listed = false
    public private(set) var userId: String?
    public private(set) var snapshots: [String: ProjectSnapshot] = [:]
    public private(set) var details: [String: ProjectDetail] = [:]
    public private(set) var detailFailures: [String: String] = [:]
    public private(set) var departed: Set<String> = []
    public var visibleProjectId: String?

    @ObservationIgnored public var isFront: () -> Bool = { true }
    @ObservationIgnored public var notify: (String) -> Void = { _ in }
    @ObservationIgnored let commands: CommandSink
    @ObservationIgnored private var views: [String: ProjectViewState] = [:]
    /// Rejoining the same project starts a new membership. Earlier reads belong to the old one.
    private final class Membership {
        var seen: UInt64 = 0
        var detailLoad: UUID?
        /// Deletions can reach the live stream before the page they belong to.
        var pagingDeletions: [String: ProjectMessage]?
    }

    @ObservationIgnored private var memberships: [String: Membership] = [:]
    @ObservationIgnored private var listWaiters: [UUID: CheckedContinuation<Void, Never>] = [:]

    public init(commands: CommandSink) {
        self.commands = commands
    }

    public func reset(userId: String?) {
        self.userId = userId
        entries = []
        invitations = []
        listTruncated = false
        listed = false
        snapshots = [:]
        details = [:]
        detailFailures = [:]
        departed = []
        visibleProjectId = nil
        views = [:]
        memberships = [:]
        finishListWaiters()
    }

    public func view(_ projectId: String) -> ProjectViewState {
        if let state = views[projectId] {
            return state
        }
        let state = ProjectViewState()
        state.startedReading = { [weak self] in self?.see(projectId, looking: true) }
        views[projectId] = state
        return state
    }

    public func project(_ projectId: String) -> ProjectEntry? {
        entries.first { $0.id == projectId } ?? details[projectId]?.project
    }

    public func isOwner(of projectId: String) -> Bool {
        guard let userId, let project = project(projectId) else { return false }
        return project.ownerUserId == userId
    }

    public func isOwn(_ message: ProjectMessage) -> Bool {
        message.isWritten(by: userId)
    }

    public func canDelete(_ message: ProjectMessage) -> Bool {
        !message.deleted && message.authorId == userId
    }

    public func member(_ userId: String, in projectId: String) -> ProjectMemberEntry? {
        details[projectId]?.members.first { $0.userId == userId }
    }

    public func member(_ userId: String) -> ProjectMemberEntry? {
        details.values.lazy.flatMap(\.members).first { $0.userId == userId }
    }

    public func friendOnly(in projectId: String) -> [ProjectMemberEntry] {
        (details[projectId]?.members ?? []).filter { $0.friendOnlyTerminals > 0 }
    }

    public func otherAuthor(of message: ProjectMessage, in projectId: String) -> ProjectMemberEntry? {
        message.authorId == userId ? nil : member(message.authorId, in: projectId)
    }

    public func invitable(_ friends: [FriendEntry], to projectId: String) -> [FriendEntry] {
        let members = Set((details[projectId]?.members ?? []).map(\.userId))
        return friends.filter { !members.contains($0.userId) }
    }

    private func membership(_ id: String) -> Membership? {
        if let current = memberships[id] { return current }
        guard !departed.contains(id) else { return nil }
        let current = Membership()
        memberships[id] = current
        return current
    }

    private func see(_ projectId: String, looking: Bool) {
        guard let member = membership(projectId) else { return }
        view(projectId).unread = 0
        let position = max(snapshots[projectId]?.messages.last?.position ?? 0, member.seen)
        let listedUnread = entries.first { $0.id == projectId }?.unread == true
        guard isFront(), (looking && listedUnread) || position > member.seen else { return }
        commands.request("project.seen", [
            "projectId": .string(projectId), "position": .uint(position), "looking": .bool(looking),
        ]) { [weak self] result in
            guard let self, memberships[projectId] === member else { return }
            switch result {
            case .success: member.seen = max(member.seen, position)
            case let .failure(error): report(error)
            }
        }
    }

    public func markShownRead() {
        for (projectId, state) in views where state.reading {
            see(projectId, looking: true)
        }
    }

    public func receive(_ event: RuntimeEvent) throws {
        switch event.type {
        case "projects.snapshot":
            try receiveList(event)
        case "project.snapshot":
            try receiveSnapshot(event.value("content"))
        case "project.result":
            if let id = event.string("projectId"), let operation = event.string("operation"),
               operation == "project.leave" || operation == "project.delete"
            {
                forget([id])
            }
        default:
            break
        }
    }

    public func refreshList() async {
        let sent = commands.send("project.list")
        guard CommandSink.didAcceptSynchronously(sent) else {
            report(sent.map(RuntimeError.rejected) ?? RuntimeError.unavailable)
            return
        }
        let id = UUID()
        let timeout = Task { [weak self] in
            try? await Task.sleep(for: .seconds(6))
            self?.finishListWaiter(id)
        }
        await withCheckedContinuation { continuation in
            listWaiters[id] = continuation
        }
        timeout.cancel()
    }

    public func open(_ projectId: String) async {
        async let detail: Void = openDetail(projectId)
        async let messages: Void = read(projectId)
        _ = await (detail, messages)
    }

    public func loadDetail(_ projectId: String) async throws {
        guard let member = membership(projectId) else { return }
        let load = UUID()
        member.detailLoad = load
        detailFailures[projectId] = nil
        defer {
            if member.detailLoad == load { member.detailLoad = nil }
        }
        do {
            let reply = try await commands.request("project.open", ["projectId": .string(projectId)])
            guard memberships[projectId] === member, member.detailLoad == load else { return }
            let project: ProjectEntry = try reply.value("project")
            guard project.id == projectId else { throw RuntimeError.unavailable }
            let listed = entries.first { $0.id == projectId }
            details[projectId] = try ProjectDetail(project: listed ?? project, members: reply.value("members"))
        } catch {
            if memberships[projectId] === member, member.detailLoad == load, !(error is CancellationError) {
                detailFailures[projectId] = error.localizedDescription
            }
            throw error
        }
    }

    public func prefetchDetails() async {
        for project in entries.prefix(24)
            where details[project.id] == nil && detailFailures[project.id] == nil && memberships[project.id]?.detailLoad == nil
        {
            do {
                try await loadDetail(project.id)
            } catch {
                return
            }
        }
    }

    public func read(_ projectId: String, before: UInt64? = nil) async {
        guard let member = membership(projectId) else { return }
        let state = view(projectId)
        guard !state.loading else { return }
        state.loading = true
        state.readFailure = nil
        if before != nil { member.pagingDeletions = [:] }
        defer {
            member.pagingDeletions = nil
            if memberships[projectId] === member { state.loading = false }
        }
        do {
            let reply = try await act(projectId, ProjectAction.read(before: before))
            guard memberships[projectId] === member else { return }
            if before != nil {
                let page: ProjectSnapshot = try reply.value("content")
                guard page.projectId == projectId else { throw RuntimeError.unavailable }
                // A history page adds earlier messages. Keep the current repositories and live replacements.
                if var current = snapshots[projectId] {
                    current.merge(page, pending: member.pagingDeletions)
                    snapshots[projectId] = current
                } else {
                    snapshots[projectId] = page
                }
            } else if snapshots[projectId] == nil {
                throw RuntimeError.unavailable
            }
        } catch is CancellationError {
            return
        } catch {
            guard memberships[projectId] === member else { return }
            state.readFailure = error.localizedDescription
        }
    }

    public func readEarlier(_ projectId: String, before anchor: ProjectMessage) async -> Bool {
        let state = view(projectId)
        guard !state.loading else { return false }
        await read(projectId, before: anchor.position)
        guard !Task.isCancelled, !state.followsLatest, state.readFailure == nil,
              let messages = snapshots[projectId]?.messages, let first = messages.first else { return false }
        return first.position < anchor.position && messages.contains { $0.id == anchor.id }
    }

    @discardableResult
    func act(_ projectId: String, _ action: [String: JSONValue]) async throws -> RuntimeEvent {
        guard let member = membership(projectId) else { throw RuntimeError.unavailable }
        let reply = try await commands.request("project.act", ["projectId": .string(projectId), "action": .object(action)])
        guard memberships[projectId] === member else { throw CancellationError() }
        guard reply.string("projectId") == projectId else { throw RuntimeError.unavailable }
        return reply
    }

    private func openDetail(_ projectId: String) async {
        try? await loadDetail(projectId)
    }

    private func receiveList(_ event: RuntimeEvent) throws {
        let received: [ProjectEntry] = try event.value("projects")
        let receivedInvitations: [ProjectInvitationEntry] = try event.value("invitations")
        let truncated = event.payload["projectsTruncated"] == .bool(true)
        let present = Set(received.map(\.id))
        entries = received
        invitations = receivedInvitations
        listed = true
        listTruncated = truncated || event.payload["invitationsTruncated"] == .bool(true)
        departed.subtract(present)
        if !truncated {
            forget(Set(memberships.keys).subtracting(present))
        }
        for project in received {
            if memberships[project.id] == nil { memberships[project.id] = Membership() }
            if let detail = details[project.id], detail.project != project {
                details[project.id] = ProjectDetail(project: project, members: detail.members)
            }
        }
        if let visible = visibleProjectId, !departed.contains(visible), truncated || present.contains(visible) {
            Task { try? await loadDetail(visible) }
        }
        finishListWaiters()
    }

    private func forget(_ projects: Set<String>) {
        guard !projects.isEmpty else { return }
        departed.formUnion(projects)
        for project in projects {
            snapshots[project] = nil
            memberships[project] = nil
            details[project] = nil
            detailFailures[project] = nil
            if let state = views[project] {
                state.loading = false
                state.readFailure = nil
                state.unread = 0
                state.fresh = []
                state.readingMessage = nil
                state.repositoryFilter = nil
                state.issues = [:]
                if state.message.isEmpty, state.notes.isEmpty, state.pendingPost == nil, state.returnedPost == nil {
                    views[project] = nil
                }
            }
        }
    }

    private func receiveSnapshot(_ received: ProjectSnapshot) {
        var next = received
        let projectId = next.projectId
        guard let member = membership(projectId) else { return }
        for change in received.replacements {
            member.pagingDeletions?[change.id] = change
        }
        let state = view(projectId)
        if let post = state.pendingPost, received.messages.contains(where: { $0.id == post.id && isOwn($0) }) {
            state.confirmPost(post.id)
        }
        if let previous = snapshots[projectId] {
            if next.clearedPosition > previous.clearedPosition {
                state.unread = 0
            }
            if !state.reading {
                state.unread += next.newMessages(after: previous, userId: userId)
            }
            next.merge(previous)
            if previous.tasks.map(\.version) != next.tasks.map(\.version), !state.shown.contains(.tasks) {
                state.fresh.insert(.tasks)
            }
            if previous.repositories.map(\.id) != next.repositories.map(\.id) {
                let current = Set(next.repositories.map(\.id))
                state.issues = state.issues.filter { current.contains($0.key) }
                if let filter = state.repositoryFilter, !current.contains(filter) { state.repositoryFilter = nil }
                if !state.shown.contains(.repositories) { state.fresh.insert(.repositories) }
            }
        }
        next.replacements = []
        snapshots[projectId] = next
        if state.reading {
            see(projectId, looking: false)
        }
    }

    private func finishListWaiter(_ id: UUID) {
        listWaiters.removeValue(forKey: id)?.resume()
    }

    private func finishListWaiters() {
        let waiters = Array(listWaiters.values)
        listWaiters.removeAll()
        for waiter in waiters {
            waiter.resume()
        }
    }
}
