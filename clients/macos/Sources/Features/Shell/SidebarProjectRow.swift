import KodosiBridge
import KodosiDesign
import SwiftUI

struct SidebarProjectRow: View {
    @Environment(AppDependencies.self) private var deps
    @Environment(\.theme) private var theme
    let project: ProjectEntry
    let selected: Bool
    let pill: Namespace.ID
    @State private var dropping = false

    var body: some View {
        let live = deps.sessions.inProject(project.id)
        Button { deps.openProject(project) } label: {
            HStack(spacing: 9) {
                ProjectSigil(key: project.id, size: 22).fold(.project(project.id), at: .row)
                Text(project.name).appTextStyle(.body).fontWeight(selected || project.unread ? .medium : .regular)
                    .foregroundStyle(theme.colors.ink).lineLimit(1)
                Spacer(minLength: 4)
                if project.unread {
                    NewDot().padding(.trailing, 4).transition(AnyTransition.pop)
                } else if live.contains(where: \.needsYou) {
                    StatusSign(form: .hand).transition(AnyTransition.pop)
                } else if live.contains(where: \.working) {
                    BreathingDot(color: theme.colors.glowOrange, size: 6).padding(.trailing, 4)
                }
            }
            .padding(.horizontal, 8).frame(height: 34)
            .background {
                if selected {
                    SelectionPill(namespace: pill)
                }
            }
            .hoverRow(selected: selected)
            .overlay { DropSlot(radius: Radius.md, shown: dropping) }
        }
        .buttonStyle(.plain)
        .contextMenu {
            Button(project.unread ? "Mark as read" : "Mark as unread") { deps.projects.markUnread(project.id, !project.unread) }
        }
        .projectDrop(project.id, deps: deps, targeted: $dropping)
        .animation(theme.motion.snappy, value: dropping)
        .accessibilityIdentifier("projects.project.\(AccessibilityIdentifier.token(project.id))")
        .accessibilityAddTraits(selected ? .isSelected : [])
        .accessibilityValue(project.unread ? Text("New messages") : Text(verbatim: ""))
        .animation(theme.motion.snappy, value: project.unread)
    }
}

struct SidebarInvitationRow: View {
    @Environment(AppDependencies.self) private var deps
    @Environment(\.theme) private var theme
    let invitation: ProjectInvitationEntry

    var body: some View {
        VStack(alignment: .leading, spacing: 8) {
            HStack(spacing: 9) {
                ProjectSigil(key: invitation.projectId, size: 22)
                VStack(alignment: .leading, spacing: 1) {
                    Text(invitation.projectName).appTextStyle(.body).fontWeight(.medium).foregroundStyle(theme.colors.ink).lineLimit(1)
                    Text("\(invitation.inviterName) invited you").appTextStyle(.caption).foregroundStyle(theme.colors.inkMuted).lineLimit(1)
                }
            }
            HStack(spacing: 6) {
                Button("Join") { deps.respond(to: invitation, accept: true) }
                    .buttonStyle(.kodosi(.primary, size: .small))
                    .accessibilityIdentifier("projects.invitation.\(AccessibilityIdentifier.token(invitation.id)).join")
                Button("Not now") { deps.respond(to: invitation, accept: false) }
                    .buttonStyle(.kodosi(.ghost, size: .small))
            }
        }
        .padding(10)
        .frame(maxWidth: .infinity, alignment: .leading)
        .raised(Radius.lg, fill: theme.colors.raised)
        .padding(.vertical, 2)
    }
}
