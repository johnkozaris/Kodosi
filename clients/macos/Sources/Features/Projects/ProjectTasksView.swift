import KodosiBridge
import KodosiDesign
import SwiftUI

struct ProjectTasksView: View {
    @Environment(AppDependencies.self) private var deps
    @Environment(\.theme) private var theme
    let projectId: String
    let state: ProjectViewState
    @Bindable var workspace: ProjectWorkspace
    @FocusState private var adding: Bool

    private var repositories: [ProjectRepository] {
        deps.projects.snapshots[projectId]?.repositories ?? []
    }

    var body: some View {
        if let snapshot = deps.projects.snapshots[projectId] {
            ProjectTasks(projectId: projectId, snapshot: snapshot) { composer }
        }
    }

    private var composer: some View {
        VStack(alignment: .leading, spacing: 10) {
            HStack(spacing: 10) {
                Image(icon: .add).font(scaled: 12, weight: .bold)
                    .foregroundStyle(adding ? theme.colors.accentStrong : theme.colors.inkFaint)
                TextField("Add a task", text: $workspace.task.title)
                    .textFieldStyle(.plain).appTextStyle(.callout).focused($adding)
                    .onSubmit(create).accessibilityIdentifier("project.task.title")
                if !repositories.isEmpty {
                    ProjectTaskFilter(state: state, repositories: repositories)
                }
                if workspace.task.canCreate {
                    Button("Add", action: create).buttonStyle(.kodosi(.primary, size: .small)).disabled(workspace.busy)
                        .accessibilityIdentifier("project.task.create").transition(AnyTransition.pop)
                } else {
                    IconButton(title: "Add issues", symbol: .issue, identifier: "project.task.issues", size: 28,
                               open: workspace.showsIssuePicker)
                    {
                        workspace.showsIssuePicker = true
                    }
                    .kodosiPopover(isPresented: $workspace.showsIssuePicker, alignment: .trailing) {
                        IssuePicker(projectId: projectId).padding(12).frame(width: 420)
                    }
                    .transition(AnyTransition.pop)
                }
            }
            .padding(.leading, 14).padding(.trailing, 6).frame(height: 40)
            if adding || !workspace.task.description.isEmpty || !workspace.task.repositoryIds.isEmpty || workspace.task.issueRepositoryId != nil {
                ProjectTaskContext(draft: $workspace.task, repositories: repositories) { issueChoice }
                    .padding(.horizontal, 14).padding(.bottom, 12)
                    .transition(AnyTransition.unfold)
            }
        }
        .raised(Radius.xl, fill: theme.colors.raised, elevation: adding ? .lifted : .resting)
        .overlay {
            RoundedRectangle(cornerRadius: Radius.xl, style: .continuous).strokeBorder(theme.colors.accent.opacity(adding ? 0.5 : 0), lineWidth: 1.5)
        }
        .animation(theme.motion.spring, value: adding)
        .animation(theme.motion.snappy, value: workspace.task.title.isEmpty)
    }

    private var issueChoice: some View {
        let chosen = repositories.first { $0.id == workspace.task.issueRepositoryId }
        return Menu {
            if chosen != nil {
                Button("No issue") { workspace.task.issueRepositoryId = nil }
                Divider()
            }
            ForEach(repositories) { repository in
                Button(repository.name) { workspace.task.issueRepositoryId = repository.id }
            }
        } label: {
            Tag(text: chosen.map { String(localized: "Issue in \($0.name)") } ?? String(localized: "Open as an issue"),
                symbol: .issue, tone: chosen == nil ? .neutral : .accent)
        }
        .menuStyle(.button).buttonStyle(.plain).menuIndicator(.hidden).fixedSize()
        .accessibilityIdentifier("project.task.issue")
    }

    private func create() {
        let draft = workspace.task
        guard draft.canCreate, !workspace.busy else { return }
        workspace.busy = true
        deps.commands.attempt { [projects = deps.projects] in
            defer { workspace.busy = false }
            try await projects.createTask(draft, in: projectId)
            if workspace.task == draft {
                workspace.task = ProjectTaskDraft()
            }
        }
    }
}
