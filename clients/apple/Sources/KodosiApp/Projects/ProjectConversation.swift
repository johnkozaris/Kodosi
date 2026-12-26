import KodosiBridge
import KodosiDesign
import SwiftUI

/// The chat of a project, with the box to write in it. The app that shows it opens a session when a link asks for one.
public struct ProjectConversation: View {
    @Environment(ProjectStore.self) private var projects
    @Environment(SessionStore.self) private var sessions
    let projectId: String
    let snapshot: ProjectSnapshot
    let steps: [ProjectWelcome.Step]

    public init(projectId: String, snapshot: ProjectSnapshot, steps: [ProjectWelcome.Step]) {
        self.projectId = projectId
        self.snapshot = snapshot
        self.steps = steps
    }

    public var body: some View {
        let state = projects.view(projectId)
        let targets = Mentions.targets(
            members: projects.members(of: projectId),
            sessions: sessions.inProject(projectId),
            userId: projects.userId,
        )
        let composer = ProjectComposer(projectId: projectId, targets: targets)
        let transcript = ProjectTranscript(projectId: projectId, snapshot: snapshot, steps: steps, targets: targets, state: state)
        Group {
            #if os(macOS)
                VStack(spacing: 0) {
                    transcript
                    composer
                }
            #else
                transcript.safeAreaInset(edge: .bottom) { composer }
            #endif
        }
        .onAppear { state.showConversation() }
        .onDisappear { state.hideConversation() }
    }
}

/// The messages of a project. It begins at its end, or at the message that the person read when they left it.
private struct ProjectTranscript: View {
    private struct Row: Identifiable {
        let message: ProjectMessage
        let previous: ProjectMessage?
        let next: ProjectMessage?

        var id: String {
            message.id
        }
    }

    @Environment(ProjectStore.self) private var projects
    @Environment(\.theme) private var theme
    let projectId: String
    let snapshot: ProjectSnapshot
    let steps: [ProjectWelcome.Step]
    let targets: [MentionTarget]
    @Bindable var state: ProjectViewState
    @State private var begins: String?
    @State private var position: ScrollPosition

    init(projectId: String, snapshot: ProjectSnapshot, steps: [ProjectWelcome.Step], targets: [MentionTarget], state: ProjectViewState) {
        self.projectId = projectId
        self.snapshot = snapshot
        self.steps = steps
        self.targets = targets
        self.state = state
        let left = state.followsLatest ? nil : snapshot.messages.first { $0.id == state.readingMessage }?.id
        _begins = State(initialValue: left)
        // A page that was once told to stand at its end goes back there when the box below takes its room.
        _position = State(initialValue: left == nil ? ScrollPosition(edge: .bottom) : ScrollPosition())
    }

    var body: some View {
        let messages = state.displayedMessages(snapshot.messages)
        let rows = messages.indices.map { index in
            Row(message: messages[index], previous: index > 0 ? messages[index - 1] : nil,
                next: index + 1 < messages.count ? messages[index + 1] : nil)
        }
        let pending = state.pendingPost?.id
        let new = projects.newMessages(in: projectId)
        SteadyScrollView(page: messages.isEmpty ? .center : .top) {
            if messages.isEmpty {
                ProjectWelcome(name: projects.project(projectId)?.name ?? "", key: projectId, steps: steps)
                    .frame(maxWidth: .infinity)
            }
            // Each message is a part of its own, so older ones that come in above change none of them.
            ConversationPage(parts: ConversationPart.parts(rows) { _ in true }, following: state.followsLatest, position: $position,
                             begins: begins, arrives: .rise, reading: { state.readingMessage = $0 })
            {
                if snapshot.hasOlder, let first = snapshot.messages.first {
                    EarlierKey(loading: state.loading, identifier: "project.messages.earlier") {
                        state.followsLatest = false
                        projects.commands.attempt { try await projects.read(projectId, before: first.position) }
                    }
                    .padding(.bottom, 10)
                } else if snapshot.historyTrimmed, !messages.isEmpty {
                    Text("Kodosi removed the oldest messages to make space for new ones.")
                        .appTextStyle(.caption)
                        .foregroundStyle(theme.colors.inkFaint)
                        .multilineTextAlignment(.center)
                        .frame(maxWidth: .infinity)
                        .padding(.bottom, 10)
                }
                if let first = messages.first, let date = ProjectDates.parse(first.createdAt) {
                    DayDivider(date: date)
                }
            } content: { part in
                ForEach(part.rows) { row in
                    ProjectMessageRow(projectId: projectId, message: row.message, pending: row.id == pending,
                                      previous: row.previous, next: row.next, targets: targets)
                }
            }
            .padding(.horizontal, 14)
            .padding(.vertical, messages.isEmpty ? 0 : 10)
            .frame(maxWidth: 760)
            .frame(maxWidth: .infinity)
        }
        .onAppear {
            if !snapshot.messages.contains(where: { $0.id == state.readingMessage }) { state.followsLatest = true }
        }
        .onDisappear {
            if state.followsLatest { state.readingMessage = nil }
        }
        .showsMessageWords()
        .followsEnd($state.followsLatest, position: $position)
        .scrollDismissesKeyboard(.interactively)
        .onChange(of: messages.last?.id) { _, _ in
            guard state.followsLatest else { return }
            // The person's own message moves at once, also when it comes back to them.
            if state.sending || state.returned != nil {
                withTransaction(\.disablesAnimations, true) { position.scrollTo(edge: .bottom) }
            } else {
                withAnimation(theme.motion.soft) { position.scrollTo(edge: .bottom) }
            }
        }
        .overlay(alignment: .bottom) {
            ZStack {
                if !state.followsLatest, !messages.isEmpty {
                    LatestKey(unread: new) {
                        state.followsLatest = true
                        withAnimation(theme.motion.soft) { position.scrollTo(edge: .bottom) }
                    }
                    .accessibilityIdentifier("project.messages.latest")
                }
            }
            .animation(theme.motion.spring, value: state.followsLatest)
            .animation(theme.motion.snappy, value: new)
        }
    }
}
