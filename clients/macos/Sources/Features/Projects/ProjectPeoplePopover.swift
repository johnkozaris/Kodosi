import KodosiBridge
import KodosiDesign
import SwiftUI

struct ProjectPeoplePopover: View {
    @Environment(AppDependencies.self) private var deps
    @Environment(\.theme) private var theme
    @Environment(\.personActions) private var personActions
    let project: ProjectEntry
    let workspace: ProjectWorkspace
    @State private var invited: Set<String> = []

    private var isOwner: Bool {
        deps.projects.isOwner(of: project.id)
    }

    private var candidates: [FriendEntry] {
        deps.projects.invitable(deps.people.friends, to: project.id)
    }

    var body: some View {
        VStack(alignment: .leading, spacing: 16) {
            VStack(alignment: .leading, spacing: 2) {
                Text("In this project").appTextStyle(.caption).foregroundStyle(theme.colors.inkFaint).padding(.leading, 8)
                ForEach(project.members, id: \.userId) { member in memberRow(member) }
            }
            if isOwner {
                VStack(alignment: .leading, spacing: 2) {
                    Text("Invite").appTextStyle(.caption).foregroundStyle(theme.colors.inkFaint).padding(.leading, 8)
                    if candidates.isEmpty {
                        Button { workspace.peopleVisible = false; deps.workbench.section = .people } label: {
                            MenuRow(title: String(localized: "Add friends"), symbol: .personAdd)
                        }.buttonStyle(.plain)
                    }
                    ForEach(candidates) { friend in
                        let name = friend.personName
                        let sent = invited.contains(friend.userId)
                        HStack(spacing: 10) {
                            PersonAvatar(name: name, key: friend.userId, size: 26)
                            Text(name).appTextStyle(.body).foregroundStyle(theme.colors.ink).lineLimit(1)
                            Spacer(minLength: 8)
                            Button(sent ? "Invited" : "Invite") { invite(friend) }
                                .buttonStyle(.kodosi(sent ? .ghost : .tinted, size: .small)).disabled(sent || friend.identityChanged)
                                .accessibilityIdentifier("project.invite.\(friend.handle)")
                        }
                        .padding(.horizontal, 8).frame(height: 38)
                        .help(friend.identityChanged ? String(localized: "Their identity changed. Trust them in Friends first.") : "")
                    }
                }
            }
        }
        .padding(10)
        .popoverSheet(width: 300)
        .animation(theme.motion.snappy, value: invited)
    }

    private func memberRow(_ member: ProjectMemberEntry) -> some View {
        let name = member.personName
        return HStack(spacing: 10) {
            PersonAvatar(name: name, key: member.userId, size: 26, isSelf: member.userId == deps.account.userId)
            VStack(alignment: .leading, spacing: 0) {
                Text(member.listedName(you: deps.account.userId))
                    .appTextStyle(.body).foregroundStyle(theme.colors.ink).lineLimit(1)
                Text(verbatim: "@\(member.handle)").appTextStyle(.caption).fontWeight(.regular).foregroundStyle(theme.colors.inkFaint)
            }
            Spacer(minLength: 8)
            if member.isOwner {
                Tag(text: String(localized: "Owner"))
            }
            if member.userId != deps.account.userId {
                Menu {
                    if isOwner {
                        Button("Remove from project", role: .destructive) { remove(member) }
                    }
                    Button("Block…", role: .destructive) { act(personActions.block, on: member) }
                    Button("Report…", role: .destructive) { act(personActions.report, on: member) }
                } label: {
                    Image(icon: .more).font(.system(size: 11, weight: .semibold)).foregroundStyle(theme.colors.inkFaint)
                        .frame(width: 24, height: 24).contentShape(Circle())
                }
                .menuStyle(.button).buttonStyle(.plain).menuIndicator(.hidden).fixedSize()
                .accessibilityLabel(Text("Options for \(name)"))
            }
        }
        .padding(.horizontal, 8).frame(height: 40)
    }

    private func act(_ ask: (PersonEntry) -> Void, on member: ProjectMemberEntry) {
        workspace.peopleVisible = false
        ask(member.person)
    }

    private func invite(_ friend: FriendEntry) {
        invited.insert(friend.userId)
        deps.commands.attempt { [projects = deps.projects] in
            do {
                try await projects.invite(friend.userId, to: project.id)
            } catch {
                invited.remove(friend.userId)
                throw error
            }
        }
    }

    private func remove(_ member: ProjectMemberEntry) {
        deps.commands.attempt { [projects = deps.projects] in try await projects.remove(member, from: project.id) }
    }
}
