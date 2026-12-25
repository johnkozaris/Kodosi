import KodosiBridge
import KodosiDesign
import SwiftUI

struct ProjectScreen: View {
    @Environment(AppModel.self) private var model
    @Environment(\.theme) private var theme
    @Environment(\.horizontalSizeClass) private var sizeClass
    @Environment(\.verticalSizeClass) private var height
    @Environment(\.dismiss) private var dismiss
    @Environment(\.openRoute) private var openRoute
    let projectId: String
    @State private var width: CGFloat = 0
    @State private var leaving = false

    private var projects: ProjectStore {
        model.projects
    }

    private var wide: Bool {
        sizeClass == .regular && width >= 720
    }

    var body: some View {
        @Bindable var screen = model.projectScreen(projectId)
        let kind = contentKind(screen)
        content(kind, screen: screen)
            .frame(maxWidth: .infinity, maxHeight: .infinity)
            .background(wide || screen.part != .conversation ? theme.colors.surface : theme.colors.sheet)
            .onGeometryChange(for: CGFloat.self) { $0.size.width } action: { width = $0 }
            .navigationTitle(projects.project(projectId)?.name ?? "")
            .navigationBarTitleDisplayMode(.inline)
            .toolbar { toolbar(screen) }
            .toolbarVisibility(wide ? .automatic : .hidden, for: .tabBar)
            .safeAreaBar(edge: .top) {
                if !wide, height != .compact, kind != .departed {
                    picker(screen)
                        .background(screen.part == .conversation ? theme.colors.sheet : theme.colors.surface)
                }
            }
            .showsProject(projectId, in: projects)
            .sheet(isPresented: $screen.showsInfo, onDismiss: finishLeaving) {
                ProjectInfoSheet(projectId: projectId) {
                    leaving = true
                    screen.showsInfo = false
                }
            }
            .asksAboutPeople()
            .environment(\.openURL, OpenURLAction(handler: open))
            .sensoryFeedback(.selection, trigger: screen.part) { _, _ in !wide }
            .sensoryFeedback(.selection, trigger: screen.beside) { _, _ in wide }
    }

    private enum ContentKind: Equatable {
        case leaving, departed, failed(String), loading, parts
    }

    private func contentKind(_ screen: ProjectScreenState) -> ContentKind {
        if leaving {
            return .leaving
        }
        if projects.project(projectId) == nil {
            return projects.listed ? .departed : .loading
        }
        let drawsSnapshot = wide || screen.part != .sessions
        let state = projects.view(projectId)
        if drawsSnapshot, projects.snapshots[projectId] == nil {
            return state.readFailure.map(ContentKind.failed) ?? .loading
        }
        return .parts
    }

    private func content(_ kind: ContentKind, screen: ProjectScreenState) -> some View {
        ZStack {
            switch kind {
            case .leaving:
                Color.clear
            case .departed:
                EmptyState(title: "You are no longer in this project", message: "It ended, or someone removed you.") {
                    ProjectSigil(key: projectId, size: 56)
                } actions: {
                    Button("Back to projects") { dismiss() }
                        .buttonStyle(.kodosi(.primary))
                        .accessibilityIdentifier("projects.departed.back")
                }
                .transition(.opacity)
            case let .failed(failure):
                ProjectRecovery(message: failure) { Task { await projects.read(projectId) } }
                    .transition(.opacity)
            case .loading:
                ProjectSkeleton()
                    .transition(.opacity)
            case .parts:
                parts(screen)
                    .transition(.opacity)
            }
        }
        .animation(theme.motion.fade, value: kind)
    }

    @ContentBuilder
    private func parts(_ screen: ProjectScreenState) -> some View {
        let snapshot = projects.snapshots[projectId]
        if wide, let snapshot {
            HStack(alignment: .top, spacing: 12) {
                VStack(spacing: 0) {
                    dock([.sessions, .tasks], selection: screen.beside) { screen.beside = $0 }
                    part(screen.beside, snapshot: snapshot, in: screen)
                }
                .frame(maxWidth: .infinity, maxHeight: .infinity)
                ProjectConversation(projectId: projectId, snapshot: snapshot, steps: steps(screen))
                    .frame(width: min(480, max(340, width * 0.4)))
                    .clipShape(RoundedRectangle(cornerRadius: Radius.xl, style: .continuous))
                    .raised(Radius.xl, fill: theme.colors.sheet)
                    .padding(.bottom, 12)
            }
            .padding(.trailing, 12)
        } else {
            part(screen.part, snapshot: snapshot, in: screen)
        }
    }

    private func part(_ part: ProjectPart, snapshot: ProjectSnapshot?, in screen: ProjectScreenState) -> some View {
        ZStack {
            Group {
                if part == .sessions {
                    ProjectSessions(projectId: projectId)
                } else if let snapshot {
                    if part == .conversation {
                        ProjectConversation(projectId: projectId, snapshot: snapshot, steps: steps(screen))
                    } else {
                        ProjectTasks(projectId: projectId, snapshot: snapshot) { ProjectTaskEntry(projectId: projectId, repositories: snapshot.repositories) }
                    }
                }
            }
            .id(part)
            .transition(.asymmetric(
                insertion: .opacity.combined(with: .offset(y: theme.motion.reduced ? 0 : 6)),
                removal: .opacity,
            ))
        }
        .animation(theme.motion.snappy, value: part)
    }

    private func steps(_ screen: ProjectScreenState) -> [ProjectWelcome.Step] {
        func show(_ part: ProjectPart) {
            screen.part = part
            screen.beside = part
        }
        let invite = ProjectWelcome.Step(
            title: "Invite people", symbol: .personAdd, tint: TileTint.blue, done: projects.members(of: projectId).count > 1,
        ) { screen.showsInfo = true }
        return (projects.isOwner(of: projectId) ? [invite] : []) + [
            .init(title: "Add a session", symbol: .terminal, tint: TileTint.graphite,
                  done: model.sessions.ofProject[projectId] != nil) { show(.sessions) },
            .init(title: "Put up a task", symbol: .tasks, tint: TileTint.orange,
                  done: projects.snapshots[projectId]?.tasks.isEmpty == false) { show(.tasks) },
        ]
    }

    private func picker(_ screen: ProjectScreenState) -> some View {
        dock([.conversation, .tasks, .sessions], selection: screen.part) { screen.part = $0 }
    }

    private func dock(_ parts: [ProjectPart], selection: ProjectPart, select: @escaping (ProjectPart) -> Void) -> some View {
        ProjectDock(projectId: projectId, parts: parts, selection: selection, select: select)
            .padding(.vertical, height == .compact ? 0 : 8)
            .frame(maxWidth: .infinity)
    }

    @ContentBuilder
    private func toolbar(_ screen: ProjectScreenState) -> some ToolbarContent {
        if let project = projects.project(projectId) {
            ToolbarItem(placement: .principal) {
                HStack(spacing: 12) {
                    Button { screen.showsInfo = true } label: { ProjectHeader(project: project) }
                        .buttonStyle(PressScaleStyle(scale: 0.97))
                        .accessibilityHint(Text("Shows the people and settings of this project"))
                        .accessibilityIdentifier("projects.header")
                    if !wide, height == .compact {
                        picker(screen).fixedSize()
                    }
                }
            }
            .sharedBackgroundVisibility(.hidden)
            ToolbarItem(placement: .topBarTrailing) {
                Button { screen.showsInfo = true } label: {
                    AvatarStack(people: members, size: 26, limit: 3)
                }
                .buttonStyle(PressScaleStyle())
                .accessibilityLabel(Text("Project members"))
                .accessibilityIdentifier("projects.members")
            }
            .sharedBackgroundVisibility(.hidden)
        }
    }

    private var members: [AvatarStack.Person] {
        projects.members(of: projectId).map { member in
            AvatarStack.Person(id: member.userId, name: member.personName, isSelf: member.userId == projects.userId)
        }
    }

    private func open(_ url: URL) -> OpenURLAction.Result {
        guard let id = Mentions.terminalId(in: url) else { return .systemAction }
        if model.sessions.session(id) != nil {
            openRoute(SessionRoute(sessionId: id))
        } else {
            model.show(String(localized: "This session is no longer available."))
        }
        return .handled
    }

    private func finishLeaving() {
        if leaving {
            dismiss()
        }
    }
}

private struct ProjectHeader: View {
    @Environment(AppModel.self) private var model
    @Environment(\.theme) private var theme
    let project: ProjectEntry

    var body: some View {
        let sessions = model.sessions.ofProject[project.id]?.count ?? 0
        HStack(spacing: 9) {
            ProjectSigil(key: project.id, size: 28)
            VStack(alignment: .leading, spacing: 1) {
                Text(project.name)
                    .appTextStyle(.headline)
                    .foregroundStyle(theme.colors.ink)
                    .lineLimit(1)
                ProjectFacts(people: project.members.count, sessions: sessions)
            }
        }
        .accessibilityElement(children: .combine)
    }
}
