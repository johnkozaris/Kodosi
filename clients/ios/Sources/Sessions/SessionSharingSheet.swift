import KodosiBridge
import KodosiDesign
import SwiftUI

struct SessionSharingSheet: View {
    @Environment(AppModel.self) private var model
    @Environment(\.dismiss) private var dismiss
    @Environment(\.theme) private var theme
    let sessionId: String
    @State private var addingFriend = false

    var body: some View {
        NavigationStack {
            Group {
                if let session = model.sessions.session(sessionId) {
                    content(session)
                } else {
                    SessionStateCard(symbol: .boltOff, title: String(localized: "This session has ended."), message: nil, working: false) {
                        EmptyView()
                    }
                }
            }
            .background(theme.colors.surface)
            .navigationTitle("Sharing")
            .navigationBarTitleDisplayMode(.inline)
            .toolbar {
                ToolbarItem(placement: .cancellationAction) {
                    IconButton(title: "Done", symbol: .close, identifier: "terminal.sharing.done", size: 32) { dismiss() }
                }
                .sharedBackgroundVisibility(.hidden)
            }
        }
        .presentationDetents([.medium, .large])
        .kodosiSheet()
        .sheet(isPresented: $addingFriend) { AddFriendSheet() }
    }

    private func content(_ session: RuntimeSession) -> some View {
        let here = model.viewers(of: session)
        return ScrollView {
            VStack(alignment: .leading, spacing: 18) {
                HStack(spacing: 11) {
                    AgentMark(session: session, size: 34, activity: session.mark(rested: .awake))
                    VStack(alignment: .leading, spacing: 2) {
                        Text(session.isOwner ? String(localized: "Share \(session.name)") : session.name)
                            .appTextStyle(.headline).foregroundStyle(theme.colors.ink).lineLimit(1)
                        Label("Encrypted end to end", icon: .lock.fill).appTextStyle(.caption).foregroundStyle(theme.colors.inkMuted)
                    }
                }
                if !here.isEmpty {
                    HStack(spacing: 8) {
                        AvatarStack(people: here, size: 22)
                        Text("Here now").appTextStyle(.footnote).foregroundStyle(theme.colors.inkMuted)
                    }
                }
                ListGroup {
                    ListRow(session.hostLabel, subtitle: session.hostState(online: model.account.online), symbol: .computer(model.power.system(of: session.hostDeviceId)),
                            tint: TileTint.graphite)
                    if let path = session.workingDir {
                        ListRow(HostPath.folderName(path), subtitle: path, monoSubtitle: true, symbol: .folder, tint: TileTint.amber)
                    }
                    ListRow(access(session), symbol: .shared, tint: TileTint.blue)
                        .accessibilityElement(children: .combine)
                        .accessibilityIdentifier("terminal.sharing.access")
                }
                if session.isOwner {
                    SessionSharingEditor(session, current: model.sessions.session, projects: model.projects, people: model.people,
                                         addFriend: { addingFriend = true }, dismiss: { dismiss() })
                }
            }
            .padding(20)
            .frame(maxWidth: 640, alignment: .leading)
            .frame(maxWidth: .infinity)
        }
    }

    private func access(_ session: RuntimeSession) -> String {
        if !session.isOwner {
            let owner = session.ownerName ?? session.hostLabel
            return session.projectName.map { String(localized: "Shared by \(owner) in \($0)") } ?? String(localized: "Shared by \(owner)")
        }
        return session.ownerAccessLabel(model.personName)
    }
}
