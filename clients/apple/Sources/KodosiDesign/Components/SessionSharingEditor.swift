import KodosiBridge
import SwiftUI

public struct SessionSharingEditor: View {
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
    @State private var selection: Selection
    @State private var saving = false
    @State private var failure: String?

    public init(
        _ session: RuntimeSession, current: @escaping (String) -> RuntimeSession?,
        projects: ProjectStore, people: PeopleStore, addFriend: @escaping () -> Void, dismiss: @escaping () -> Void,
    ) {
        self.session = session
        self.current = current
        self.projects = projects
        self.people = people
        self.addFriend = addFriend
        self.dismiss = dismiss
        _selection = State(initialValue: Selection(session.audience))
    }

    private var available: Bool {
        if let id = selection.projectId { return projects.project(id) != nil }
        let added = selection.people.subtracting(selection.original.people)
        return added.isEmpty || added.isSubset(of: people.eligibleFriendIds)
    }

    private var actionTitle: String {
        if saving { return String(localized: "Sharing…", bundle: .module) }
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
        VStack(alignment: .leading, spacing: 18) {
            #if os(macOS)
                SteadyScrollView {
                    VStack(alignment: .leading, spacing: 18) { choices }
                        .frame(maxWidth: .infinity, alignment: .leading)
                }
                .frame(maxHeight: 300).fixedSize(horizontal: false, vertical: true)
            #else
                choices
            #endif
            if let failure {
                ErrorNote(message: failure).transition(AnyTransition.rise)
            }
            Button(action: save) {
                Text(actionTitle).frame(maxWidth: .infinity).shimmer(saving)
            }
            .buttonStyle(.kodosi(.primary, size: .large))
            .disabled(saving || !selection.changed || !session.canOpen || !available ||
                (selection.projectId == selection.original.projectId && session.status == .offline))
            #if os(macOS)
                .accessibilityIdentifier("sharing.save")
            #else
                .accessibilityIdentifier("terminal.sharing.save")
            #endif
            VStack(alignment: .leading, spacing: 6) {
                Text("Everyone you share with gets full control of this session.", bundle: .module)
                if selection.projectId != nil {
                    Text("Your friends in the project get full control, including friends who join later.", bundle: .module)
                }
            }
            .appTextStyle(.caption).fontWeight(.regular).foregroundStyle(theme.colors.inkFaint)
            .fixedSize(horizontal: false, vertical: true)
        }
        .onChange(of: session.audience) { reset() }
        .onChange(of: available) { if !available { reset() } }
    }

    private func reset() {
        failure = !saving && selection.changed ? RuntimeError.sessionChanged.localizedDescription : nil
        selection = Selection(session.audience)
    }

    private func edit(_ change: (inout Selection) -> Void) {
        failure = nil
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
                        .buttonStyle(PressScaleStyle()).disabled(saving)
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
        .disabled(saving || blocked || session.status == .offline)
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
        guard !saving, edit.changed else { return }
        saving = true
        failure = nil
        Task {
            defer { saving = false }
            do {
                let latest = current(edit.original.id)
                if edit.projectId != edit.original.projectId {
                    try await projects.attach(edit.original, to: edit.projectId, current: latest)
                } else {
                    try await people.share(edit.original, with: edit.people, current: latest)
                }
                dismiss()
            } catch RuntimeError.declined {
            } catch {
                failure = error.localizedDescription
            }
        }
    }
}
