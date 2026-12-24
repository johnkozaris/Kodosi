import KodosiBridge
import KodosiDesign
import SwiftUI

struct ProjectCreateSheet: View {
    @Environment(PeopleStore.self) private var people
    @Environment(ProjectStore.self) private var projects
    @Environment(\.theme) private var theme
    @Environment(\.dismiss) private var dismiss
    let created: (String) -> Void
    @State private var name = ""
    @State private var invited: Set<String> = []
    @State private var making = Attempt()
    @FocusState private var focused: Bool

    /// Something is typed. Whether it can be a name, the engine says.
    private var valid: Bool {
        !name.allSatisfy(\.isWhitespace)
    }

    var body: some View {
        VStack(spacing: 22) {
            VStack(spacing: 18) {
                ProjectSigil(key: name.isEmpty ? "new" : name, size: 68)
                    .animation(theme.motion.spring, value: name)
                TextField("Launch week", text: $name)
                    .focused($focused)
                    .submitLabel(.done)
                    .onSubmit(create)
                    .accessibilityLabel(Text("Project name"))
                    .accessibilityIdentifier("projects.create.name")
                Text("Everyone in the project shares its conversation. Your sessions in it go to your friends.")
                    .appTextStyle(.caption).fontWeight(.regular)
                    .foregroundStyle(theme.colors.inkFaint)
                    .multilineTextAlignment(.center)
            }
            friends
            if let failure = making.failure {
                ErrorNote(message: failure).transition(AnyTransition.rise)
            }
        }
        .animation(theme.motion.spring, value: making.failure)
        .animation(theme.motion.snappy, value: invited)
        .sheetPage(Text("New project"), width: 520, detents: [.medium, .large], leave: .cancel("projects.create.cancel", busy: making.running)) {
            Button(action: create) {
                Text(making.running ? "Making…" : "Make project").shimmer(making.running)
            }
            .disabled(!valid || making.running)
            .accessibilityIdentifier("projects.create.confirm")
        }
        .sensoryFeedback(.success, trigger: making.done)
        .sensoryFeedback(.selection, trigger: invited)
        .onAppear { focused = true }
    }

    private var friends: some View {
        VStack(alignment: .leading, spacing: 10) {
            Text("Invite friends").appTextStyle(.subhead).foregroundStyle(theme.colors.inkMuted).padding(.leading, 4)
            if people.friends.isEmpty {
                Text("Add friends in Settings to invite them.")
                    .appTextStyle(.footnote)
                    .foregroundStyle(theme.colors.inkMuted)
                    .padding(.leading, 4)
            } else {
                VStack(alignment: .leading, spacing: 14) {
                    FlowLayout(spacing: 10) {
                        ForEach(people.friends) { friend in
                            choice(friend)
                        }
                    }
                    ForEach(people.friends.filter(\.identityChanged)) { friend in
                        ChangedIdentityNote(name: friend.personName)
                    }
                }
                .padding(12)
                .frame(maxWidth: .infinity, alignment: .leading)
                .raised(Radius.xl)
            }
        }
        .frame(maxWidth: .infinity, alignment: .leading)
    }

    private func choice(_ friend: FriendEntry) -> some View {
        let selected = invited.contains(friend.userId)
        return Button {
            if selected {
                invited.remove(friend.userId)
            } else {
                invited.insert(friend.userId)
            }
        } label: {
            FriendChoice(name: friend.personName, key: friend.userId, selected: selected, changed: friend.identityChanged,
                         blocked: friend.identityChanged && !selected)
        }
        .buttonStyle(PressScaleStyle())
        .disabled(friend.identityChanged || making.running)
        .accessibilityLabel(Text(friend.personName))
        .accessibilityValue(friend.identityChanged ? Text("New identity") : Text(verbatim: ""))
        .accessibilityHint(friend.identityChanged ? Text("Their identity changed. Trust them in Friends first.") : Text(verbatim: ""))
        .accessibilityAddTraits(selected ? .isSelected : [])
        .accessibilityIdentifier("projects.create.friend.\(AccessibilityIdentifier.token(friend.userId))")
    }

    private func create() {
        guard valid else { return }
        let friends = people.friends.map(\.userId).filter { invited.contains($0) }
        making.run {
            try await created(projects.create(name: name, inviting: friends))
            dismiss()
        }
    }
}
