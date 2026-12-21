import KodosiBridge
import KodosiDesign
import SwiftUI

struct ProjectRepositoriesView: View {
    @Environment(AppDependencies.self) private var deps
    @Environment(\.theme) private var theme
    @Namespace private var chip
    let projectId: String
    let state: ProjectViewState
    @Bindable var workspace: ProjectWorkspace
    @State private var refresh = 0

    private var repositories: [ProjectRepository] {
        deps.projects.snapshots[projectId]?.repositories ?? []
    }

    private var selected: ProjectRepository? {
        repositories.first { $0.id == workspace.selectedRepository } ?? repositories.first
    }

    var body: some View {
        let selected = selected
        VStack(spacing: 0) {
            if repositories.isEmpty {
                SteadyScrollView {
                    VStack(spacing: 14) {
                        IconTile(symbol: .repository, tint: TileTint.purple, size: 52)
                        Text("Link a repository").appTextStyle(.title).foregroundStyle(theme.colors.ink)
                        RepositoryPicker(projectId: projectId)
                            .padding(12).raised(Radius.xl)
                    }
                    .frame(width: 440).padding(.top, 48).frame(maxWidth: .infinity)
                }
            } else {
                HStack(spacing: 8) {
                    SteadyScrollView(.horizontal) {
                        HStack(spacing: 2) {
                            ForEach(repositories) { repository in repositoryChip(repository, active: selected?.id == repository.id) }
                        }
                        .padding(3)
                    }
                    .scrollIndicators(.never).wellCapsule().fixedSize(horizontal: false, vertical: true)
                    Spacer(minLength: 0)
                    IconButton(title: "Link a repository", symbol: .add, identifier: "project.repository.new", size: 30,
                               open: workspace.showsRepositoryPicker)
                    {
                        workspace.showsRepositoryPicker = true
                    }
                    .kodosiPopover(isPresented: $workspace.showsRepositoryPicker, alignment: .trailing) {
                        RepositoryPicker(projectId: projectId) { workspace.showsRepositoryPicker = false }
                            .padding(12).frame(width: 400)
                    }
                }
                .padding(.horizontal, 8).padding(.bottom, 6)
                if let selected {
                    let list = state.issues[selected.id]
                    if let list, !list.loading {
                        if let failure = list.failure {
                            ProjectRecovery(message: failure) { refresh += 1 }
                        } else {
                            issues(selected, entries: list.entries)
                        }
                    } else {
                        ProjectSkeleton()
                    }
                }
            }
        }
        .task(id: "\(selected?.id ?? ""):\(refresh)") {
            if let selected {
                workspace.selectedRepository = selected.id
                await deps.projects.loadIssues(selected.id, in: projectId)
            }
        }
        .showsProjectPart(.repositories, of: state)
    }

    private func repositoryChip(_ repository: ProjectRepository, active: Bool) -> some View {
        Button {
            if active {
                refresh += 1
            } else {
                withAnimation(theme.motion.snappy) { workspace.selectedRepository = repository.id }
            }
        } label: {
            HStack(spacing: 6) {
                Image(icon: .repository).font(scaled: 10, weight: .semibold)
                Text(repository.name).lineLimit(1)
            }
            .appTextStyle(.footnote).fontWeight(.medium)
            .foregroundStyle(active ? theme.colors.ink : theme.colors.inkMuted)
            .padding(.horizontal, 11).frame(height: 28)
            .background {
                if active {
                    RaisedBackground(shape: Capsule(), fill: theme.colors.raised, elevation: .resting)
                        .matchedGeometryEffect(id: "chip", in: chip)
                }
            }
            .contentShape(Capsule())
        }
        .buttonStyle(.plain).help(Text(verbatim: "\(repository.host)/\(repository.owner)/\(repository.repository)"))
        .accessibilityAddTraits(active ? .isSelected : [])
        .accessibilityIdentifier("project.repository.\(AccessibilityIdentifier.token(repository.id))")
    }

    private func issues(_ repository: ProjectRepository, entries: [ProjectIssue]) -> some View {
        ScrollView {
            LazyVStack(spacing: 6) {
                ForEach(entries) { issue in
                    let imported = deps.projects.snapshots[projectId]?.tasks.contains { $0.issue?.url == issue.url } == true
                    HStack(alignment: .center, spacing: 12) {
                        Image(icon: issue.closed ? .done.fill : .issue)
                            .font(scaled: 15).foregroundStyle(issue.closed ? theme.colors.inkFaint : theme.colors.ready)
                        VStack(alignment: .leading, spacing: 3) {
                            Text(issue.title).appTextStyle(.body).fontWeight(.medium).foregroundStyle(theme.colors.ink).lineLimit(2)
                            Text(verbatim: "#\(issue.number)" + (issue.assignees.isEmpty ? "" : " · " + issue.assignees.joined(separator: ", ")))
                                .appTextStyle(.caption).fontWeight(.regular).foregroundStyle(theme.colors.inkFaint).lineLimit(1)
                        }
                        .frame(maxWidth: .infinity, alignment: .leading)
                        Button {
                            add(issue, from: repository)
                        } label: {
                            Label(imported ? String(localized: "In tasks") : String(localized: "Add to tasks"),
                                  icon: imported ? .check : .add)
                                .contentTransition(.symbolEffect(.replace))
                        }
                        .buttonStyle(.kodosi(imported ? .ghost : .tinted, size: .small)).disabled(imported || workspace.busy)
                        .accessibilityLabel(imported ? Text("Added to tasks") : Text("Add \(issue.title) to tasks"))
                    }
                    .padding(.horizontal, 14).padding(.vertical, 11)
                    .raised(Radius.lg)
                }
                if entries.isEmpty {
                    Text("No open issues.").appTextStyle(.footnote).foregroundStyle(theme.colors.inkMuted).padding(40)
                }
            }
            .padding(.horizontal, 18).padding(.top, 6).padding(.bottom, 24)
            .frame(maxWidth: 760).frame(maxWidth: .infinity)
        }
    }

    private func add(_ issue: ProjectIssue, from repository: ProjectRepository) {
        guard !workspace.busy else { return }
        workspace.busy = true
        state.failure = nil
        Task {
            defer { workspace.busy = false }
            do {
                try await deps.projects.importIssue(issue.number, from: repository.id, in: projectId)
            } catch { state.failure = error.localizedDescription }
        }
    }
}
