import KodosiBridge
import KodosiDesign
import SwiftUI

struct ProjectTaskRow: View {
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
            HStack(alignment: .firstTextBaseline, spacing: 12) {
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
            .swipeKeys(edge: .leading, allowsFullSwipe: true) {
                if task.changesHere {
                    Button { change(task.closed ? .reopen : .close) } label: {
                        Label(task.closed ? "Reopen" : "Complete", icon: task.closed ? .reopen : .done)
                    }
                    .tint(task.closed ? TileTint.graphite : theme.colors.ready)
                }
            }
            .swipeKeys(edge: .trailing, allowsFullSwipe: true) {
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
        } else if !task.closed, task.changesHere, !expanded {
            Button { change(.claim) } label: {
                Text(pending == .claim ? "Picking up…" : "Pick up").shimmer(pending == .claim)
            }
            .buttonStyle(.kodosi(.tinted, size: .small))
            .disabled(pending != nil)
            #if os(macOS)
                .opacity(hovered || pending == .claim ? 1 : 0)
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
