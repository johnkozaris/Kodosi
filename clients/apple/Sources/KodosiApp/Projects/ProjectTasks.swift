import KodosiBridge
import KodosiDesign
import SwiftUI

/// The tasks of a project in their lanes. `header` is where the app adds a task. A task opens in its place on the Mac
/// and in a sheet on the phone.
public struct ProjectTasks<Header: View>: View {
    @Environment(ProjectStore.self) private var projects
    @Environment(\.theme) private var theme
    let projectId: String
    let snapshot: ProjectSnapshot
    let header: Header
    @State private var opened: OpenedTask?

    private struct OpenedTask: Identifiable, Equatable {
        let id: String
    }

    public init(projectId: String, snapshot: ProjectSnapshot, @ContentBuilder header: () -> Header) {
        self.projectId = projectId
        self.snapshot = snapshot
        self.header = header()
    }

    private var state: ProjectViewState {
        projects.view(projectId)
    }

    public var body: some View {
        let lanes = ProjectTaskLanes(snapshot.tasks, repository: state.repositoryFilter)
        Group {
            #if os(macOS)
                SteadyScrollView(page: .top) {
                    VStack(alignment: .leading, spacing: 8) { content(lanes) }
                        .padding(.horizontal, 18).padding(.top, 6).padding(.bottom, 24)
                        .frame(maxWidth: 760, alignment: .leading).frame(maxWidth: .infinity)
                        .animation(theme.motion.spring, value: snapshot.tasks.map { "\($0.id):\($0.closed):\($0.assignedTo ?? "")" })
                }
            #else
                List { content(lanes) }
                    .listStyle(.plain)
                    .scrollContentBackground(.hidden)
                    .frame(maxWidth: 760).frame(maxWidth: .infinity)
                    .refreshable { await projects.read(projectId) }
                    .sheet(item: $opened) { ProjectTaskSheet(projectId: projectId, taskId: $0.id) }
                    .sensoryFeedback(.success, trigger: state.finishedTasks)
            #endif
        }
        .showsProjectPart(.tasks, of: state)
    }

    @ContentBuilder
    private func content(_ lanes: ProjectTaskLanes) -> some View {
        header.listed(top: 10)
        if lanes.tasks.isEmpty {
            EmptyState(title: "No tasks yet", message: "Write one above. People and agents can pick it up.") {
                ProgressRing(value: 0, size: 44, lineWidth: 5)
            }
            .frame(minHeight: 240)
            .listed()
        }
        lane("Up for grabs", lanes.upForGrabs)
        lane("In progress", lanes.inProgress)
        if !lanes.done.isEmpty {
            DoneTasksKey(state: state, count: lanes.done.count).listed(top: 14)
            if state.showsDone {
                rows(lanes.done)
            }
        }
    }

    @ContentBuilder
    private func lane(_ title: LocalizedStringKey, _ tasks: [ProjectTask]) -> some View {
        if !tasks.isEmpty {
            HStack(spacing: 6) {
                Text(title).appTextStyle(.subhead).foregroundStyle(theme.colors.inkMuted)
                Text(tasks.count, format: .number).appTextStyle(.footnote).monospacedDigit().foregroundStyle(theme.colors.inkFaint)
            }
            .accessibilityElement(children: .combine)
            .accessibilityAddTraits(.isHeader)
            .listed(top: 14)
            rows(tasks)
        }
    }

    private func rows(_ tasks: [ProjectTask]) -> some View {
        ForEach(tasks) { task in
            #if os(macOS)
                ProjectTaskRow(projectId: projectId, task: task, expanded: opened?.id == task.id) {
                    withAnimation(theme.motion.spring) { opened = opened?.id == task.id ? nil : OpenedTask(id: task.id) }
                }
                .transition(AnyTransition.rise)
            #else
                ProjectTaskRow(projectId: projectId, task: task, expanded: false) { opened = OpenedTask(id: task.id) }
                    .listed()
            #endif
        }
    }
}

private extension View {
    func listed(top: CGFloat = 5) -> some View {
        #if os(iOS)
            listRowInsets(EdgeInsets(top: top, leading: 16, bottom: 5, trailing: 16))
                .listRowSeparator(.hidden)
                .listRowBackground(Color.clear)
        #else
            padding(.top, top - 5)
        #endif
    }
}

private struct DoneTasksKey: View {
    @Environment(\.theme) private var theme
    let state: ProjectViewState
    let count: Int

    var body: some View {
        Button {
            withAnimation(theme.motion.spring) { state.showsDone.toggle() }
        } label: {
            HStack(spacing: 6) {
                Image(icon: .disclosure)
                    .font(scaled: 8, weight: .bold)
                    .rotationEffect(.degrees(state.showsDone ? 90 : 0))
                Text("Done").appTextStyle(.subhead)
                Text(count, format: .number).appTextStyle(.footnote).monospacedDigit()
                Spacer(minLength: 0)
            }
            .foregroundStyle(theme.colors.inkMuted)
            .controlHeight(20)
            .touchTarget(Rectangle())
        }
        .buttonStyle(.plain)
        .accessibilityValue(state.showsDone ? Text("Shown") : Text("Hidden"))
        .accessibilityIdentifier("project.task.done.toggle")
    }
}

/// Shows the tasks of one repository only.
public struct ProjectTaskFilter: View {
    @Bindable var state: ProjectViewState
    let repositories: [ProjectRepository]

    public init(state: ProjectViewState, repositories: [ProjectRepository]) {
        self.state = state
        self.repositories = repositories
    }

    public var body: some View {
        Menu {
            Picker("Repository", selection: $state.repositoryFilter) {
                Text("All repositories").tag(String?.none)
                ForEach(repositories) { Text($0.name).tag(String?.some($0.id)) }
            }
            .pickerStyle(.inline)
            .labelsHidden()
        } label: {
            Label(repositories.first { $0.id == state.repositoryFilter }?.name ?? String(localized: "All"), icon: .filter).lineLimit(1)
        }
        .menuStyle(.button)
        .buttonStyle(.kodosi(.ghost, size: .small))
        .fixedSize()
        .help("Show tasks for one repository")
        .accessibilityIdentifier("project.tasks.filter")
    }
}
