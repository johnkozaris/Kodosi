import KodosiBridge
import KodosiDesign
import SwiftUI

/// The tasks of a project in their lanes. `header` is where the app adds a task. A task opens in its place on the Mac
/// and in a sheet on the phone.
public struct ProjectTasks<Header: View>: View {
    @Environment(AppCore.self) private var app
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
        app.projects.view(projectId)
    }

    public var body: some View {
        let lanes = ProjectTaskLanes(snapshot.tasks, repository: state.repositoryFilter)
        Group {
            #if os(macOS)
                SteadyScrollView {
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
                    .refreshable { await app.projects.read(projectId) }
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
            } actions: {
                EmptyView()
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

private struct ProjectTaskRow: View {
    @Environment(AppCore.self) private var app
    @Environment(\.theme) private var theme
    let projectId: String
    let task: ProjectTask
    let expanded: Bool
    let open: () -> Void
    /// The change that is on its way.
    @State private var pending: ProjectTaskChange?
    @State private var hovered = false

    private var identifier: String {
        "project.task.\(AccessibilityIdentifier.token(task.id))"
    }

    private var mine: Bool {
        task.assignedTo != nil && task.assignedTo == app.projects.userId
    }

    var body: some View {
        VStack(alignment: .leading, spacing: 0) {
            HStack(alignment: .top, spacing: 12) {
                check
                Button(action: open) {
                    VStack(alignment: .leading, spacing: 6) {
                        Text(task.title)
                            .appTextStyle(.body)
                            .fontWeight(.medium)
                            .foregroundStyle(task.closed ? theme.colors.inkMuted : theme.colors.ink)
                            .strikethrough(task.closed, color: theme.colors.inkFaint)
                            .multilineTextAlignment(.leading)
                            .lineLimit(expanded ? nil : 3)
                        ProjectTaskChips(projectId: projectId, task: task)
                    }
                    .frame(maxWidth: .infinity, alignment: .leading)
                    .contentShape(Rectangle())
                }
                .buttonStyle(.plain)
                .accessibilityIdentifier(identifier)
                trailing
            }
            .padding(.horizontal, 14).padding(.vertical, 12)
            if expanded {
                ProjectTaskDetail(projectId: projectId, task: task)
                    .padding(.leading, 45).padding(.trailing, 14).padding(.bottom, 14)
                    .transition(AnyTransition.unfold)
            }
        }
        .wash(trigger: task.version)
        .raised(Radius.lg, fill: hovered && !expanded ? theme.colors.lifted : theme.colors.raised, elevation: expanded ? .lifted : .resting)
        .overlay(alignment: .leading) {
            if mine, !task.closed {
                Capsule().fill(theme.colors.accent).frame(width: 3).padding(.vertical, 12).padding(.leading, -1)
            }
        }
        .onHover { hovered = $0 }
        .animation(theme.motion.hover, value: hovered)
        #if os(iOS)
            .swipeActions(edge: .leading, allowsFullSwipe: true) {
                if task.changesHere {
                    Button { change(task.closed ? .reopen : .close) } label: {
                        Label(task.closed ? "Reopen" : "Complete", icon: task.closed ? .reopen : .done)
                    }
                    .tint(task.closed ? TileTint.graphite : theme.colors.ready)
                }
            }
            .swipeActions(edge: .trailing, allowsFullSwipe: true) {
                if task.changesHere, !task.closed { assignment.tint(task.assignedTo == nil ? theme.colors.accent : TileTint.graphite) }
            }
            .contextMenu { menu }
        #endif
    }

    @ContentBuilder
    private var check: some View {
        if task.changesHere {
            let closed = pending.map { $0 == .close } ?? task.closed
            Button { change(task.closed ? .reopen : .close) } label: {
                Image(icon: closed ? .done.fill : .circle)
                    .font(scaled: 19, weight: .regular)
                    .foregroundStyle(closed && pending == nil ? theme.colors.ready : hovered ? theme.colors.accent : theme.colors.inkFaint)
                    .contentTransition(.symbolEffect(.replace))
                    .touchTarget()
            }
            .buttonStyle(PressScaleStyle())
            .disabled(pending != nil)
            .help(task.closed ? "Reopen" : "Complete")
            .accessibilityLabel(task.closed ? Text("Reopen \(task.title)") : Text("Complete \(task.title)"))
            .accessibilityIdentifier("\(identifier).complete")
        } else {
            Image(icon: task.closed ? .done.fill : .issue)
                .font(scaled: 19, weight: .regular)
                .foregroundStyle(task.closed ? theme.colors.ready : theme.colors.inkFaint)
                .accessibilityLabel(task.closed ? Text("Done") : Text("Open"))
        }
    }

    @ContentBuilder
    private var trailing: some View {
        if let person = task.assignedName {
            PersonAvatar(name: person, key: task.assignedTo, size: 24, isSelf: mine)
                .help(person)
                .accessibilityLabel(Text("Picked up by \(person)"))
        } else if !task.closed, task.changesHere {
            Button { change(.claim) } label: {
                Text(pending == .claim ? "Picking up…" : "Pick up").shimmer(pending == .claim)
            }
            .buttonStyle(.kodosi(.tinted, size: .small))
            .disabled(pending != nil)
            #if os(macOS)
                .opacity(hovered || expanded || pending == .claim ? 1 : 0)
            #endif
                .accessibilityLabel(Text("Pick up \(task.title)"))
                .accessibilityIdentifier("\(identifier).claim")
        }
    }

    #if os(iOS)
        private var assignment: some View {
            let free = task.assignedTo == nil
            return Button { change(free ? .claim : .release) } label: {
                Label(free ? "Pick up" : "Release", icon: free ? .hand : .undo)
            }
        }

        @ContentBuilder
        private var menu: some View {
            if task.changesHere {
                if !task.closed { assignment }
                Button { change(task.closed ? .reopen : .close) } label: {
                    Label(task.closed ? "Reopen" : "Complete", icon: task.closed ? .reopen : .done)
                }
            }
            if let issue = task.issue, let url = issue.address {
                Link(destination: url) { Label("Open issue #\(issue.number)", icon: .open) }
            }
            Button { Pasteboard.copy(task.title) } label: { Label("Copy title", icon: .copy) }
        }
    #endif

    private func change(_ change: ProjectTaskChange) {
        guard pending == nil else { return }
        pending = change
        app.commands.attempt { [projects = app.projects] in
            defer { pending = nil }
            try await projects.update(task, in: projectId, change: change)
        }
    }
}

private extension ProjectTask {
    /// The issue of a repository changes on a computer, which has the person's sign-in for it.
    var changesHere: Bool {
        #if os(iOS)
            issue == nil
        #else
            true
        #endif
    }
}

private struct ProjectTaskChips: View {
    @Environment(AppCore.self) private var app
    let projectId: String
    let task: ProjectTask

    var body: some View {
        let repositories = (app.projects.snapshots[projectId]?.repositories ?? []).filter { task.repositoryIds.contains($0.id) }
        let terminal = task.terminalId.flatMap(app.sessions.session)
        let note = task.closed ? task.note.flatMap { $0.isEmpty ? nil : $0 } : nil
        if !repositories.isEmpty || task.issue != nil || terminal != nil || note != nil {
            FlowLayout(spacing: 5) {
                ForEach(repositories) { Tag(text: $0.name, symbol: .repository) }
                if let issue = task.issue {
                    Tag(text: "#\(issue.number)", symbol: .issue)
                }
                if let terminal {
                    Tag(text: terminal.name, symbol: .terminal, tone: terminal.working ? .accent : .neutral)
                }
                if let note {
                    Tag(text: note, symbol: .quote, tone: .ready)
                }
            }
        }
    }
}

/// What a task is about, its result, and what can happen to it next.
private struct ProjectTaskDetail: View {
    @Environment(AppCore.self) private var app
    @Environment(\.theme) private var theme
    let projectId: String
    let task: ProjectTask
    var finished: () -> Void = {}
    @State private var pending: ProjectTaskChange?
    @State private var failure: String?

    private var state: ProjectViewState {
        app.projects.view(projectId)
    }

    var body: some View {
        VStack(alignment: .leading, spacing: 12) {
            if !task.description.isEmpty {
                ProjectMessageText(text: task.description, targets: [])
                    .appTextStyle(.body)
                    .lineSpacing(2)
                    .foregroundStyle(theme.colors.inkMuted)
                    .tint(theme.colors.accentStrong)
                    .textSelection(.enabled)
            }
            if let issue = task.issue, let url = issue.address {
                Link(destination: url) { Label("Open issue #\(issue.number)", icon: .open) }
                    .buttonStyle(.kodosi(.secondary, size: .small))
                    .accessibilityIdentifier("project.task.issue.open")
            }
            if task.changesHere {
                controls
            } else {
                Text("Its repository is in charge of this task. Change it there, or from Kodosi on a computer.")
                    .appTextStyle(.footnote)
                    .foregroundStyle(theme.colors.inkFaint)
                    .fixedSize(horizontal: false, vertical: true)
            }
            if let failure {
                ErrorNote(message: failure).transition(AnyTransition.rise)
            }
        }
    }

    @ContentBuilder
    private var controls: some View {
        let state = state
        TextField("Result or pull request link", text: Binding(
            get: { state.notes[task.id] ?? task.note ?? "" }, set: { state.notes[task.id] = $0 },
        ), axis: .vertical)
            .lineLimit(1 ... 4)
            .accessibilityIdentifier("project.task.note")
        HStack(spacing: 8) {
            if task.closed {
                key("Reopen", .reopen, .ghost)
            } else if task.assignedTo == nil {
                key("Pick up", .claim, .tinted)
            } else {
                key("Release", .release, .ghost)
            }
            Spacer(minLength: 0)
            key(task.closed ? "Save note" : "Complete", .close, .primary, note: state.notes[task.id])
                .disabled(task.closed && !state.canSaveNote(for: task))
        }
    }

    private func key(_ title: LocalizedStringKey, _ change: ProjectTaskChange, _ kind: KodosiButtonStyle.Kind, note: String? = nil) -> some View {
        Button { perform(change, note: note) } label: { Text(title).shimmer(pending == change) }
        #if os(macOS)
            .buttonStyle(.kodosi(kind, size: .small))
        #else
            .buttonStyle(.kodosi(kind))
        #endif
            .disabled(pending != nil)
            .accessibilityIdentifier("project.task.detail.\(change.rawValue)")
    }

    private func perform(_ change: ProjectTaskChange, note: String?) {
        guard pending == nil else { return }
        pending = change
        failure = nil
        Task { [projects = app.projects] in
            defer { pending = nil }
            do {
                try await projects.update(task, in: projectId, change: change, note: note)
                if change == .close, !task.closed, projects.view(projectId).notes[task.id] == nil { finished() }
            } catch {
                failure = error.localizedDescription
            }
        }
    }
}

/// What a new task says beside its title, and the repositories that it belongs to.
public struct ProjectTaskContext<More: View>: View {
    @Binding var draft: ProjectTaskDraft
    let repositories: [ProjectRepository]
    let more: More

    public init(draft: Binding<ProjectTaskDraft>, repositories: [ProjectRepository], @ContentBuilder more: () -> More = { EmptyView() }) {
        _draft = draft
        self.repositories = repositories
        self.more = more()
    }

    public var body: some View {
        VStack(alignment: .leading, spacing: 8) {
            TextField("Context for whoever picks it up", text: $draft.description, axis: .vertical)
                .textFieldStyle(.plain).appTextStyle(.body).lineLimit(2 ... 8)
                .accessibilityIdentifier("project.task.description")
            if !repositories.isEmpty {
                FlowLayout(spacing: 6) {
                    ForEach(repositories) { repository in
                        let on = draft.repositoryIds.contains(repository.id)
                        Button {
                            draft.repositoryIds.formSymmetricDifference([repository.id])
                        } label: {
                            Tag(text: repository.name, symbol: on ? .check : .repository, tone: on ? .accent : .neutral).touchTarget()
                        }
                        .buttonStyle(PressScaleStyle())
                        .accessibilityAddTraits(on ? .isSelected : [])
                        .accessibilityIdentifier("project.task.repository.\(AccessibilityIdentifier.token(repository.id))")
                    }
                    more
                }
            }
        }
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

#if os(iOS)
    private struct ProjectTaskSheet: View {
        @Environment(AppCore.self) private var app
        @Environment(\.theme) private var theme
        @Environment(\.dismiss) private var dismiss
        let projectId: String
        let taskId: String

        var body: some View {
            NavigationStack {
                Group {
                    if let task = app.projects.snapshots[projectId]?.tasks.first(where: { $0.id == taskId }) {
                        ScrollView {
                            VStack(alignment: .leading, spacing: 18) {
                                status(task)
                                Text(task.title)
                                    .appTextStyle(.title)
                                    .foregroundStyle(theme.colors.ink)
                                    .textSelection(.enabled)
                                    .fixedSize(horizontal: false, vertical: true)
                                ProjectTaskChips(projectId: projectId, task: task)
                                ProjectTaskDetail(projectId: projectId, task: task) { dismiss() }
                            }
                            .padding(20)
                            .frame(maxWidth: 640, alignment: .leading)
                            .frame(maxWidth: .infinity)
                        }
                    } else {
                        EmptyState(title: "This task is not here anymore") {
                            IconTile(symbol: .tasks, tint: TileTint.graphite, size: 52)
                        } actions: {
                            EmptyView()
                        }
                    }
                }
                .background(theme.colors.surface)
                .navigationTitle("Task")
                .navigationBarTitleDisplayMode(.inline)
                .toolbar {
                    ToolbarItem(placement: .cancellationAction) {
                        IconButton(title: "Done", symbol: .close, identifier: "project.task.sheet.done", size: 32) { dismiss() }
                    }
                    .sharedBackgroundVisibility(.hidden)
                }
            }
            .presentationDetents([.medium, .large])
            .kodosiSheet()
        }

        private func status(_ task: ProjectTask) -> some View {
            HStack(spacing: 8) {
                if task.closed {
                    Tag(text: String(localized: "Done"), symbol: .done, tone: .ready)
                } else if task.assignedTo == nil {
                    Tag(text: String(localized: "Up for grabs"), symbol: .empty, tone: .accent)
                } else {
                    Tag(text: String(localized: "In progress"), symbol: .hand)
                }
                if let person = task.assignedName {
                    PersonAvatar(name: person, key: task.assignedTo, size: 22, isSelf: task.assignedTo == app.projects.userId)
                    Text(person).appTextStyle(.footnote).foregroundStyle(theme.colors.inkMuted).lineLimit(1)
                }
            }
        }
    }
#endif
