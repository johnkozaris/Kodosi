import KodosiBridge
import KodosiDesign
import SwiftUI

struct ProjectHeader: View {
    @Environment(AppDependencies.self) private var deps
    @Environment(\.theme) private var theme
    let project: ProjectEntry
    let state: ProjectViewState
    @Bindable var workspace: ProjectWorkspace
    let narrow: Bool
    let selectSection: (Int) -> Void
    @State private var name = ""
    @State private var confirmDelete = false
    @State private var confirmLeave = false
    @FocusState private var nameFocused: Bool

    private var projectId: String {
        project.id
    }

    private var isOwner: Bool {
        deps.projects.isOwner(of: projectId)
    }

    private var sessions: Int {
        deps.sessions.ofProject[projectId]?.count ?? 0
    }

    var body: some View {
        HStack(spacing: 12) {
            ProjectSigil(key: projectId, size: 30)
            VStack(alignment: .leading, spacing: 1) {
                if workspace.renaming {
                    TextField("Project name", text: $name)
                        .textFieldStyle(.plain).appTextStyle(.headline).startsFocused($nameFocused).frame(maxWidth: 260)
                        .onSubmit { run { try await $0.rename(projectId, to: name) } }
                        .onExitCommand { workspace.renaming = false }
                        .onChange(of: nameFocused) { _, focused in
                            if !focused {
                                workspace.renaming = false
                            }
                        }
                        .accessibilityIdentifier("project.name.input")
                } else {
                    Text(project.name).appTextStyle(.headline).foregroundStyle(theme.colors.ink).lineLimit(1)
                        .contentTransition(.interpolate)
                }
                ProjectFacts(people: project.members.count, sessions: sessions)
                    .help("Kodosi encrypts everything in this project end to end.")
            }
            .layoutPriority(1)
            Color.clear.frame(minWidth: 8, maxWidth: .infinity).titleBarGap()
            SectionDock(items: dockItems, selection: workspace.shownSection, identifier: "project.section", named: !narrow, select: selectSection)
            Color.clear.frame(minWidth: 8, maxWidth: .infinity).titleBarGap()
            if let failure = state.failure ?? state.readFailure, !workspace.conversationVisible,
               deps.projects.snapshots[projectId] != nil || workspace.shownSection == 0
            {
                NoticeDot(message: failure) { Task { await deps.projects.read(projectId) } } dismiss: {
                    state.failure = nil
                    state.readFailure = nil
                }
            }
            Button { workspace.peopleVisible.toggle() } label: {
                AvatarStack(people: project.members.map { member in
                    AvatarStack.Person(id: member.userId, name: member.personName,
                                       isSelf: member.userId == deps.account.userId)
                }, size: 24, limit: 4, ring: theme.colors.surface)
            }
            .buttonStyle(PressScaleStyle()).help("People").accessibilityLabel(Text("Project members"))
            .accessibilityIdentifier("project.people")
            .kodosiPopover(isPresented: $workspace.peopleVisible, arrowEdge: .bottom) {
                ProjectPeoplePopover(project: project, workspace: workspace)
            }
            if workspace.conversationVisible {
                IconButton(title: "Hide conversation", symbol: .chats.fill,
                           identifier: "project.conversation.toggle", size: 30, active: true)
                {
                    workspace.conversationVisible = false
                }
                .transition(.opacity)
            } else {
                ConversationKey(projectId: projectId, workspace: workspace)
                    .transition(theme.motion.reduced ? .opacity : .scale(scale: 0.6, anchor: .trailing).combined(with: .opacity))
            }
            IconButton(title: "Project options", symbol: .more, identifier: "project.options", size: 30, open: workspace.optionsVisible) {
                workspace.optionsVisible.toggle()
            }
            .kodosiPopover(isPresented: $workspace.optionsVisible, arrowEdge: .bottom, alignment: .trailing) {
                VStack(alignment: .leading, spacing: 2) {
                    if isOwner {
                        PanelMenuRow(Text("Rename"), icon: .edit, identifier: "project.options.rename") {
                            name = project.name; workspace.renaming = true
                        }
                    }
                    PanelMenuRow(Text("Refresh"), icon: .refresh, identifier: "project.options.refresh") {
                        Task { await deps.projects.read(projectId) }
                    }
                    PanelMenuDivider()
                    if isOwner {
                        PanelMenuRow(Text("Delete project…"), icon: .trash, identifier: "project.options.delete", destructive: true) {
                            confirmDelete = true
                        }
                    } else {
                        PanelMenuRow(Text("Leave project…"), icon: .leave,
                                     identifier: "project.options.leave", destructive: true)
                        {
                            confirmLeave = true
                        }
                    }
                }
                .padding(6)
                .panelMenuWidth(200)
            }
        }
        .padding(.leading, 16).padding(.trailing, 10).frame(height: Metrics.headerHeight)
        .animation(theme.motion.snappy, value: deps.projects.newMessages(in: projectId))
        .animation(theme.motion.soft, value: workspace.conversationVisible)
        .confirmationDialog("Delete \(project.name)?", isPresented: $confirmDelete, titleVisibility: .visible) {
            Button("Delete project", role: .destructive) { run { try await $0.delete(projectId) } }
        } message: { Text("Kodosi deletes the chat and tasks for everyone. The sessions keep running.") }
        .confirmationDialog("Leave \(project.name)?", isPresented: $confirmLeave, titleVisibility: .visible) {
            Button("Leave project", role: .destructive) { run { try await $0.leave(projectId) } }
        } message: { Text("You lose its sessions and conversation until someone invites you again.") }
    }

    private var dockItems: [DockItem] {
        [
            DockItem(id: 0, title: String(localized: "Sessions"), symbol: .terminal, count: sessions),
            .projectTasks(id: 1, tasks: deps.projects.snapshots[projectId]?.tasks ?? [], fresh: state.fresh.contains(.tasks)),
            DockItem(id: 2, title: String(localized: "Repositories"), symbol: .repository,
                     count: deps.projects.snapshots[projectId]?.repositories.count ?? 0, fresh: state.fresh.contains(.repositories)),
        ]
    }

    private func run(_ work: @escaping (ProjectStore) async throws -> Void) {
        deps.commands.attempt { [projects = deps.projects] in
            try await work(projects)
            if deps.workbench.selectedProjectId == projectId { workspace.renaming = false }
        }
    }
}

private struct NoticeDot: View {
    @Environment(\.theme) private var theme
    @State private var expanded = false
    let message: String
    let retry: () -> Void
    let dismiss: () -> Void

    var body: some View {
        Button { expanded.toggle() } label: {
            Circle().fill(theme.colors.caution).frame(width: 9, height: 9).frame(width: 26, height: 26)
                .background(theme.colors.cautionSoft, in: Circle())
        }
        .buttonStyle(PressScaleStyle()).help("Something did not work").accessibilityLabel(Text("Project action failed"))
        .accessibilityIdentifier("project.failure")
        .kodosiPopover(isPresented: $expanded, arrowEdge: .bottom) {
            VStack(alignment: .leading, spacing: 14) {
                Text(message).appTextStyle(.body).foregroundStyle(theme.colors.ink).textSelection(.enabled)
                    .fixedSize(horizontal: false, vertical: true)
                HStack {
                    Button("Dismiss") { expanded = false; dismiss() }.buttonStyle(.kodosi(.ghost, size: .small))
                    Spacer()
                    Button("Try again") { expanded = false; retry() }.buttonStyle(.kodosi(.primary, size: .small))
                }
            }
            .padding(16).popoverSheet(width: 320)
        }
    }
}

private struct ConversationKey: View {
    @Environment(AppDependencies.self) private var deps
    @Environment(\.theme) private var theme
    @State private var hovered = false
    let projectId: String
    let workspace: ProjectWorkspace

    private var last: ProjectMessage? {
        deps.projects.snapshots[projectId]?.messages.last
    }

    var body: some View {
        let new = deps.projects.newMessages(in: projectId)
        Button { workspace.conversationVisible = true } label: {
            HStack(spacing: 6) {
                face.id(last?.id)
                    .transition(theme.motion.reduced ? .opacity : .scale(scale: 0.7).combined(with: .opacity))
                if new > 0 {
                    Text(new, format: .number).appTextStyle(.caption).monospacedDigit()
                        .foregroundStyle(theme.colors.accentStrong)
                        .transition(AnyTransition.pop)
                }
            }
            .padding(.leading, 5).padding(.trailing, new > 0 ? 9 : 5).frame(height: 30)
            .background {
                RaisedBackground(shape: Capsule(), fill: hovered ? theme.colors.lifted : theme.colors.raised,
                                 elevation: hovered ? .lifted : .resting)
            }
            .contentShape(Capsule())
        }
        .buttonStyle(PressScaleStyle())
        .onHover { hovered = $0 }
        .animation(theme.motion.snappy, value: last?.id)
        .animation(theme.motion.snappy, value: new)
        .animation(theme.motion.hover, value: hovered)
        .help(last.map { String(localized: "Show conversation. Last message from \($0.agent ?? $0.authorName)") } ?? String(localized: "Show conversation"))
        .accessibilityLabel(Text("Show conversation"))
        .accessibilityValue(new > 0 ? Text("\(new) new") : Text(verbatim: ""))
        .accessibilityIdentifier("project.conversation.toggle")
    }

    @ContentBuilder
    private var face: some View {
        if let last, let terminal = last.terminalId.flatMap(deps.session) {
            AgentMark(session: terminal, size: 20, activity: terminal.mark(rested: .awake))
        } else if let last {
            PersonAvatar(name: last.agent ?? last.authorName, key: last.authorId, size: 20,
                         isSelf: last.isWritten(by: deps.account.userId))
        } else {
            Image(icon: .chats).font(.system(size: 12, weight: .semibold))
                .foregroundStyle(theme.colors.inkMuted).frame(width: 20, height: 20)
        }
    }
}
