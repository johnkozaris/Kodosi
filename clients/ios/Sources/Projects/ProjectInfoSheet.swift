import KodosiBridge
import KodosiDesign
import SwiftUI

struct ProjectInfoSheet: View {
    @Environment(PeopleStore.self) private var people
    @Environment(ProjectStore.self) private var projects
    @Environment(\.theme) private var theme
    let projectId: String
    let left: () -> Void
    @State private var invited: Set<String> = []
    @State private var renaming = false
    @State private var renameDraft = ""
    @State private var confirmingEnd = false
    @State private var confirmingClear = false
    @State private var removing: ProjectMemberEntry?
    @State private var changing = Attempt()
    @State private var inviting = Attempt()

    private var owner: Bool {
        projects.isOwner(of: projectId)
    }

    private var name: String {
        projects.project(projectId)?.name ?? ""
    }

    var body: some View {
        VStack(alignment: .leading, spacing: 22) {
            VStack(spacing: 12) {
                ProjectSigil(key: projectId, size: 64)
                Text(name)
                    .appTextStyle(.title)
                    .foregroundStyle(theme.colors.ink)
                    .multilineTextAlignment(.center)
                Label("Encrypted end to end", icon: .lock.fill)
                    .appTextStyle(.caption)
                    .foregroundStyle(theme.colors.inkMuted)
            }
            .frame(maxWidth: .infinity)
            .padding(.top, 6)
            ProjectMembersSection(projectId: projectId, owner: owner) { removing = $0 }
            if owner {
                if let failure = inviting.failure {
                    ErrorNote(message: failure).transition(AnyTransition.rise)
                }
                inviteSection
            }
            ProjectRepositoriesSection(projectId: projectId)
            if let failure = changing.failure {
                ErrorNote(message: failure).transition(AnyTransition.rise)
            }
            ListGroup {
                if owner {
                    Button {
                        renameDraft = name
                        renaming = true
                    } label: {
                        ListRow(String(localized: "Rename"), symbol: .edit, tint: TileTint.graphite)
                    }
                    .buttonStyle(ListRowButtonStyle())
                    .accessibilityIdentifier("projects.rename")
                }
                Button { confirmingClear = true } label: {
                    ListRow(String(localized: "Clear chat…"), symbol: .erase, tint: TileTint.graphite)
                }
                .buttonStyle(ListRowButtonStyle())
                .disabled(projects.snapshots[projectId]?.messages.isEmpty ?? true)
                .accessibilityIdentifier("projects.clear")
                Button { confirmingEnd = true } label: {
                    ListRow(owner ? String(localized: "Delete project…") : String(localized: "Leave project…"),
                            symbol: owner ? .trash : .leave, tint: TileTint.red,
                            titleColor: theme.colors.danger)
                }
                .buttonStyle(ListRowButtonStyle())
                .accessibilityIdentifier(owner ? "projects.delete" : "projects.leave")
            }
            .disabled(changing.running)
        }
        .alert("Rename project", isPresented: $renaming) {
            TextField("Project name", text: $renameDraft)
            Button("Rename") {
                changing.run { try await projects.rename(projectId, to: renameDraft) }
            }
            .disabled(renameDraft.allSatisfy(\.isWhitespace))
            .accessibilityIdentifier("projects.rename.save")
            Button("Cancel", role: .cancel) {}
                .accessibilityIdentifier("projects.rename.cancel")
        }
        .alert(
            owner ? String(localized: "Delete \(name)?") : String(localized: "Leave \(name)?"),
            isPresented: $confirmingEnd,
        ) {
            Button(owner ? "Delete project" : "Leave project", role: .destructive, action: end)
            Button("Cancel", role: .cancel) {}
        } message: {
            if owner {
                Text("Kodosi deletes the chat and tasks for everyone. The sessions keep running.")
            } else {
                Text("You lose its sessions and conversation until someone invites you again.")
            }
        }
        .alert("Clear the chat for you?", isPresented: $confirmingClear) {
            Button("Clear chat", role: .destructive) {
                changing.run { try await projects.clearConversation(projectId) }
            }
            Button("Cancel", role: .cancel) {}
        } message: {
            Text("The messages up to now disappear from all your devices. Everyone else keeps them.")
        }
        .alert(String(localized: "Remove \(removing?.personName ?? "")?"), item: $removing) { member in
            Button("Remove from project", role: .destructive) {
                changing.run { try await projects.remove(member, from: projectId) }
            }
            Button("Cancel", role: .cancel) {}
        } message: { _ in
            Text("They lose its sessions and conversation until you invite them again.")
        }
        .asksAboutPeople()
        .sheetPage(Text("Project"), width: 640, detents: [.medium, .large], leave: .close("projects.info.done"))
        .sensoryFeedback(.success, trigger: changing.done + inviting.done)
    }

    @ContentBuilder
    private var inviteSection: some View {
        let candidates = projects.invitable(people.friends, to: projectId)
        ListGroup(title: "Invite friends") {
            if candidates.isEmpty {
                Text(people.friends.isEmpty ? "Add friends in Settings to invite them." : "All your friends are here.")
                    .appTextStyle(.footnote)
                    .foregroundStyle(theme.colors.inkMuted)
                    .padding(14)
                    .frame(maxWidth: .infinity, alignment: .leading)
            }
            ForEach(candidates) { friend in
                inviteRow(friend)
            }
        }
    }

    private func inviteRow(_ friend: FriendEntry) -> some View {
        let sent = invited.contains(friend.userId) || inviting.subject == friend.userId
        return ListRow(title: friend.personName,
                       subtitle: friend.identityChanged ? String(localized: "Their identity changed. Trust them in Friends first.") : "@\(friend.handle)")
        {
            PersonAvatar(name: friend.personName, key: friend.userId, size: 28)
        } trailing: {
            Button {
                invite(friend)
            } label: {
                Label(sent ? "Invited" : "Invite", icon: sent ? .check : .personAdd)
                    .contentTransition(.symbolEffect(.replace))
            }
            .buttonStyle(.kodosi(sent ? .ghost : .tinted, size: .small))
            .disabled(sent || inviting.running || friend.identityChanged)
            .accessibilityIdentifier("projects.invite.\(AccessibilityIdentifier.token(friend.userId))")
        }
        .animation(theme.motion.snappy, value: sent)
    }

    private func invite(_ friend: FriendEntry) {
        inviting.run(friend.userId) { [projects] in
            try await projects.invite(friend.userId, to: projectId)
            invited.insert(friend.userId)
        }
    }

    private func end() {
        changing.run { [projects, owner] in
            if owner {
                try await projects.delete(projectId)
            } else {
                try await projects.leave(projectId)
            }
            left()
        }
    }
}
