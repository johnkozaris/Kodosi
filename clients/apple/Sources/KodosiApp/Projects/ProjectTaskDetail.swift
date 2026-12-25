import KodosiBridge
import KodosiDesign
import SwiftUI

/// What a task is about, its result, and what can happen to it next.
struct ProjectTaskDetail: View {
    @Environment(ProjectStore.self) private var projects
    @Environment(\.theme) private var theme
    let projectId: String
    let task: ProjectTask
    var finished: () -> Void = {}
    @State private var changing = Attempt()

    private var state: ProjectViewState {
        projects.view(projectId)
    }

    var body: some View {
        VStack(alignment: .leading, spacing: 12) {
            if !task.description.isEmpty {
                MessageText(text: task.description, targets: [])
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
            if let failure = changing.failure {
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
        Button { perform(change, note: note) } label: { Text(title).shimmer(changing.subject == change.rawValue) }
        #if os(macOS)
            .buttonStyle(.kodosi(kind, size: .small))
        #else
            .buttonStyle(.kodosi(kind))
        #endif
            .disabled(changing.running)
            .accessibilityIdentifier("project.task.detail.\(change.rawValue)")
    }

    private func perform(_ change: ProjectTaskChange, note: String?) {
        changing.run(change.rawValue) { [projects] in
            try await projects.update(task, in: projectId, change: change, note: note)
            if change == .close, !task.closed, projects.view(projectId).notes[task.id] == nil { finished() }
        }
    }
}

struct ProjectTaskChips: View {
    @Environment(ProjectStore.self) private var projects
    @Environment(SessionStore.self) private var sessions
    let projectId: String
    let task: ProjectTask

    var body: some View {
        let repositories = (projects.snapshots[projectId]?.repositories ?? []).filter { task.repositoryIds.contains($0.id) }
        let terminal = task.terminalId.flatMap(sessions.session)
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

extension ProjectTask {
    /// The issue of a repository changes on a computer, which has the person's sign-in for it.
    var changesHere: Bool {
        #if os(iOS)
            issue == nil
        #else
            true
        #endif
    }
}

#if os(iOS)
    struct ProjectTaskSheet: View {
        @Environment(ProjectStore.self) private var projects
        @Environment(\.theme) private var theme
        @Environment(\.dismiss) private var dismiss
        let projectId: String
        let taskId: String

        var body: some View {
            Group {
                if let task = projects.snapshots[projectId]?.tasks.first(where: { $0.id == taskId }) {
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
                    .frame(maxWidth: .infinity, alignment: .leading)
                } else {
                    EmptyState(title: "This task is not here anymore") {
                        IconTile(symbol: .tasks, tint: TileTint.graphite, size: 52)
                    }
                }
            }
            .sheetPage(Text("Task"), width: 640, detents: [.medium, .large], leave: .close("project.task.sheet.done"))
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
                    PersonAvatar(name: person, key: task.assignedTo, size: 22, isSelf: task.assignedTo == projects.userId)
                    Text(person).appTextStyle(.footnote).foregroundStyle(theme.colors.inkMuted).lineLimit(1)
                }
            }
        }
    }
#endif
