import KodosiBridge
import SwiftUI

/// Whom a session is shared with. What that means and the key that does it stay in view, whatever the number of friends.
public struct SessionSharingEditor<About: View>: View {
    private struct Selection {
        let original: SessionAudience
        var projectId: String?
        var people: Set<String>

        init(_ audience: SessionAudience) {
            original = audience
            projectId = audience.projectId
            people = audience.people
        }

        var changed: Bool { projectId != original.projectId || people != original.people }
    }

    @Environment(\.theme) private var theme
    private let session: RuntimeSession
    private let current: (String) -> RuntimeSession?
    private let projects: ProjectStore
    private let people: PeopleStore
    private let addFriend: () -> Void
    private let dismiss: () -> Void
    private let about: About
    @State private var selection: Selection
    @State private var saving = Attempt()

    public init(
        _ session: RuntimeSession, current: @escaping (String) -> RuntimeSession?,
        projects: ProjectStore, people: PeopleStore, addFriend: @escaping () -> Void, dismiss: @escaping () -> Void,
        @ContentBuilder about: () -> About = { EmptyView() },
    ) {
        self.session = session
        self.current = current
        self.projects = projects
        self.people = people
        self.addFriend = addFriend
        self.dismiss = dismiss
        self.about = about()
        _selection = State(initialValue: Selection(session.audience))
    }

    /// The project that the person picked is still there.
    private var available: Bool {
        selection.projectId.map { projects.project($0) != nil } ?? true
    }

    private var actionTitle: String {
        if saving.running { return String(localized: "Sharing…", bundle: .module) }
        if !selection.changed {
            return selection.projectId != nil || !selection.people.isEmpty
                ? String(localized: "Shared", bundle: .module) : String(localized: "Share", bundle: .module)
        }
        if let projectId = selection.projectId {
            return String(localized: "Share with project \(projects.selectionLabel(projectId))", bundle: .module)
        }
        if selection.original.projectId != nil || selection.people.isEmpty {
            return String(localized: "Stop sharing", bundle: .module)
        }
        if selection.people.count == 1, let id = selection.people.first, let friend = people.friend(id) {
            return String(localized: "Share with \(friend.personName)", bundle: .module)
        }
        return String(localized: "Share with \(selection.people.count) people", bundle: .module)
    }

    public var body: some View {
        Group {
            #if os(macOS)
                VStack(alignment: .leading, spacing: 18) {
                    SteadyScrollView(upTo: 300) {
                        VStack(alignment: .leading, spacing: 18) { choices }
                            .frame(maxWidth: .infinity, alignment: .leading)
                    }
                    failure
                    key.accessibilityIdentifier("sharing.save")
                    meaning
                }
            #else
                ViewThatFits(in: .vertical) {
                    VStack(spacing: 0) {
                        ScrollView { column { about; choices } }
                            .frame(minHeight: 160, idealHeight: 160, maxHeight: .infinity)
                        column { confirmation }
                    }
                    // Very large text leaves no room for two rows of friends. Then everything scrolls, and the key comes last.
                    ScrollView { column { about; choices; confirmation } }
                }
            #endif
        }
        .onChange(of: session.audience) { reset() }
        .onChange(of: available) { if !available { reset() } }
    }

    #if os(iOS)
        private func column(@ContentBuilder _ content: () -> some View) -> some View {
            VStack(alignment: .leading, spacing: 18, content: content)
                .padding(.horizontal, 20).padding(.vertical, 12)
                .frame(maxWidth: 640, alignment: .leading).frame(maxWidth: .infinity)
        }

        @ContentBuilder private var confirmation: some View {
            meaning
            failure
            key.accessibilityIdentifier("terminal.sharing.save")
        }
    #endif

    @ContentBuilder private var failure: some View {
        if let failure = saving.failure {
            ErrorNote(message: failure).transition(AnyTransition.rise)
        }
    }

    private var key: some View {
        Button(action: save) {
            Text(actionTitle).lineLimit(3).multilineTextAlignment(.center).frame(maxWidth: .infinity).shimmer(saving.running)
        }
        .buttonStyle(.kodosi(.primary, size: .large))
        .disabled(saving.running || !selection.changed || !session.canOpen || !available ||
            (selection.projectId == selection.original.projectId && session.status == .offline))
    }

    /// What everyone who gets the session can do with it.
    private var meaning: some View {
        VStack(alignment: .leading, spacing: 6) {
            Text("Everyone you share with gets full control of this session.", bundle: .module)
            if selection.projectId != nil {
                Text("Your friends in the project get full control, including friends who join later.", bundle: .module)
            }
        }
        .appTextStyle(.caption).fontWeight(.regular).foregroundStyle(theme.colors.inkFaint)
        .fixedSize(horizontal: false, vertical: true)
    }

    private func reset() {
        saving.failure = !saving.running && selection.changed ? RuntimeError.sessionChanged.localizedDescription : nil
        selection = Selection(session.audience)
    }

    private func edit(_ change: (inout Selection) -> Void) {
        saving.failure = nil
        withAnimation(theme.motion.snappy) { change(&selection) }
    }

    private var showProjects: Bool {
        #if os(macOS)
            !projects.entries.isEmpty
        #else
            true
        #endif
    }

    @ContentBuilder
    private var choices: some View {
        if showProjects {
            VStack(alignment: .leading, spacing: 8) {
                Text("A project", bundle: .module).appTextStyle(.caption).foregroundStyle(theme.colors.inkFaint)
                if projects.entries.isEmpty {
                    Text("You have no projects yet.", bundle: .module).appTextStyle(.footnote).foregroundStyle(theme.colors.inkMuted)
                }
                FlowLayout(spacing: 6) {
                    ForEach(projects.entries) { project in
                        let selected = selection.projectId == project.id
                        Button {
                            edit {
                                $0.projectId = selected ? nil : project.id
                                $0.people = $0.original.people
                            }
                        } label: {
                            ProjectChoice(name: project.name, key: project.id, selected: selected)
                        }
                        .buttonStyle(PressScaleStyle()).disabled(saving.running)
                        .accessibilityAddTraits(selected ? .isSelected : [])
                        .accessibilityIdentifier("terminal.sharing.project.\(AccessibilityIdentifier.token(project.id))")
                    }
                }
            }
        }
        if selection.projectId == nil, selection.original.projectId == nil {
            VStack(alignment: .leading, spacing: 8) {
                Text("Friends", bundle: .module).appTextStyle(.caption).foregroundStyle(theme.colors.inkFaint)
                if session.status == .offline {
                    Text("\(session.hostLabel) is offline. Share with friends when it is back.", bundle: .module)
                        .appTextStyle(.footnote).foregroundStyle(theme.colors.inkMuted)
                        .fixedSize(horizontal: false, vertical: true)
                }
                if people.friends.isEmpty {
                    Button(action: addFriend) { Label(String(localized: "Add a friend", bundle: .module), icon: .personAdd) }
                        .buttonStyle(.kodosi(.secondary))
                        .accessibilityIdentifier("terminal.sharing.addFriend")
                } else {
                    FlowLayout(spacing: 10) {
                        ForEach(people.friends) { friend in friendChip(friend) }
                    }
                    #if os(macOS)
                    .padding(3)
                    #endif
                    #if os(iOS)
                        ForEach(people.friends.filter { $0.identityChanged && !selection.people.contains($0.userId) }) { friend in
                            ChangedIdentityNote(name: friend.personName)
                        }
                    #endif
                }
            }
            .transition(.opacity)
        }
    }

    private func friendChip(_ friend: FriendEntry) -> some View {
        let name = friend.personName
        let selected = selection.people.contains(friend.userId)
        let blocked = friend.identityChanged && !selected
        let label = "\(name) (@\(friend.handle))"
        let hint = String(localized: "Their identity changed. Trust them in Friends first.", bundle: .module)
        #if os(macOS)
            let ring = theme.colors.raised
        #else
            let ring = theme.colors.surface
        #endif
        return Button {
            edit { $0.people.formSymmetricDifference([friend.userId]) }
        } label: {
            FriendChoice(name: name, key: friend.userId, selected: selected, changed: friend.identityChanged, blocked: blocked, ring: ring)
        }
        .buttonStyle(PressScaleStyle())
        .disabled(saving.running || blocked || session.status == .offline)
        .accessibilityLabel(Text(verbatim: label))
        .accessibilityValue(friend.identityChanged ? Text("New identity", bundle: .module) : Text(verbatim: ""))
        .accessibilityHint(Text(verbatim: blocked ? hint : ""))
        .accessibilityAddTraits(selected ? .isSelected : [])
        .accessibilityIdentifier("terminal.sharing.friend.\(AccessibilityIdentifier.token(friend.userId))")
        #if os(macOS)
            .help(blocked ? hint : label)
        #endif
    }

    private func save() {
        let edit = selection
        guard edit.changed else { return }
        saving.run {
            let latest = current(edit.original.id)
            if edit.projectId != edit.original.projectId {
                try await projects.attach(edit.original, to: edit.projectId, current: latest)
            } else {
                try await people.share(edit.original, with: edit.people, current: latest)
            }
            dismiss()
        }
    }
}

private struct ProjectChoice: View {
    @Environment(\.theme) private var theme
    let name: String
    let key: String
    let selected: Bool

    var body: some View {
        HStack(spacing: 7) {
            ProjectSigil(key: key, size: 18)
            Text(name).appTextStyle(.footnote).fontWeight(.medium).lineLimit(1)
            if selected {
                Image(icon: .check).font(scaled: 9, weight: .bold)
                    .foregroundStyle(theme.colors.accentStrong).transition(AnyTransition.pop)
            }
        }
        .foregroundStyle(selected ? theme.colors.ink : theme.colors.inkMuted)
        .padding(.leading, 5).padding(.trailing, 10).controlHeight(28)
        .background {
            if selected {
                RaisedBackground(shape: Capsule(), fill: theme.colors.lifted, elevation: .resting)
            } else {
                WellBackground(shape: Capsule())
            }
        }
        .touchTarget()
    }
}
