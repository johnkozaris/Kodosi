import KodosiBridge
import KodosiDesign
import SwiftUI

/// The chat of a project, with the box to write in it. The app that shows it opens a session when a link asks for one.
public struct ProjectConversation: View {
    @Environment(ProjectStore.self) private var projects
    @Environment(SessionStore.self) private var sessions
    @Environment(\.theme) private var theme
    let projectId: String
    let snapshot: ProjectSnapshot
    let steps: [ProjectWelcome.Step]
    @State private var position = ScrollPosition(edge: .bottom)

    private struct Row: Identifiable {
        let message: ProjectMessage
        let previous: ProjectMessage?
        let next: ProjectMessage?

        var id: String {
            message.id
        }
    }

    public init(projectId: String, snapshot: ProjectSnapshot, steps: [ProjectWelcome.Step]) {
        self.projectId = projectId
        self.snapshot = snapshot
        self.steps = steps
    }

    private var state: ProjectViewState {
        projects.view(projectId)
    }

    public var body: some View {
        let targets = Mentions.targets(
            members: projects.members(of: projectId),
            sessions: sessions.inProject(projectId),
            userId: projects.userId,
        )
        let composer = ProjectComposer(projectId: projectId, targets: targets)
        Group {
            #if os(macOS)
                VStack(spacing: 0) {
                    transcript(targets)
                    composer
                }
            #else
                transcript(targets).safeAreaInset(edge: .bottom) { composer }
            #endif
        }
        .showsProjectPart(.conversation, of: state)
        .onAppear {
            guard !state.followsLatest else { return }
            guard let reading = state.readingMessage, snapshot.messages.contains(where: { $0.id == reading }) else {
                state.followsLatest = true
                return
            }
            position.scrollTo(id: reading, anchor: .top)
        }
        .onDisappear {
            if state.followsLatest { state.readingMessage = nil }
        }
    }

    private func transcript(_ targets: [MentionTarget]) -> some View {
        @Bindable var state = state
        let messages = state.displayedMessages(snapshot.messages)
        let rows = messages.indices.map { index in
            Row(message: messages[index], previous: index > 0 ? messages[index - 1] : nil,
                next: index + 1 < messages.count ? messages[index + 1] : nil)
        }
        let pending = state.pendingPost?.id
        let new = projects.newMessages(in: projectId)
        return SteadyScrollView(page: messages.isEmpty ? .center : .top) {
            if messages.isEmpty {
                ProjectWelcome(name: projects.project(projectId)?.name ?? "", key: projectId, steps: steps)
                    .frame(maxWidth: .infinity)
            }
            // Each message is a part of its own, so older ones that come in above change none of them.
            ConversationPage(parts: ConversationPart.parts(rows) { _ in true }, following: state.followsLatest, position: $position,
                             arrives: .rise, reading: { state.readingMessage = $0 })
            {
                if snapshot.hasOlder, let first = snapshot.messages.first {
                    EarlierKey(loading: state.loading, identifier: "project.messages.earlier") { showEarlier(than: first) }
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
        .showsMessageWords()
        .followsEnd($state.followsLatest, position: $position)
        .scrollDismissesKeyboard(.interactively)
        .onChange(of: messages.last?.id) { _, _ in
            guard state.followsLatest else { return }
            // The person's own message moves at once, also when it comes back to them.
            if state.sending || state.failure != nil {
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

    private func showEarlier(than first: ProjectMessage) {
        state.followsLatest = false
        Task { _ = await projects.readEarlier(projectId, before: first) }
    }
}
