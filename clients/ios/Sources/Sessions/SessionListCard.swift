import KodosiBridge
import KodosiDesign
import SwiftUI

struct SessionListCard: View {
    @Environment(AppModel.self) private var model
    @Environment(\.theme) private var theme
    let session: RuntimeSession
    let sign: StatusSign.Form?
    let viewers: [AvatarStack.Person]
    var showsOwner = true
    var showsFolder = true
    var badged = true
    let open: () -> Void

    private var saysState: Bool {
        session.isTroubled || session.connectionState == .connecting || session.status != .running
    }

    var body: some View {
        SessionCard(session: session, rested: session.canOpen ? .awake : .asleep, badged: badged, muted: !session.canOpen, open: open) {
            if saysState, session.unreachable(online: model.account.online) {
                Text("Offline").foregroundStyle(theme.colors.caution).lineLimit(1)
            } else {
                SessionCaption(session: session, fallback: (showsFolder ? session.folderName : nil) ?? session.agent.label)
            }
        } accessory: {
            HStack(spacing: 8) {
                if !viewers.isEmpty {
                    AvatarStack(people: viewers, size: 20, limit: 3)
                }
                if session.workingHelpers > 0 {
                    HelperMarks(session: session).transition(AnyTransition.pop)
                }
                if let sign {
                    StatusSign(form: sign, size: 13).transition(AnyTransition.pop)
                } else if session.isTroubled {
                    Circle().fill(theme.colors.caution).frame(width: 6, height: 6)
                        .accessibilityLabel(Text(session.statusLabel(online: model.account.online)))
                } else if showsOwner, !session.isOwner, let owner = session.ownerName {
                    PersonAvatar(name: owner, key: session.ownerUserId, size: 20)
                }
            }
        }
        .animation(theme.motion.snappy, value: sign)
        .animation(theme.motion.snappy, value: session.workingHelpers > 0)
        .accessibilityValue(session.projectName.map { Text("In \($0)") } ?? Text(verbatim: ""))
    }
}

struct SessionCaption: View {
    @Environment(\.theme) private var theme
    @AppStorage(SummaryFirst.storageKey) private var summaryFirst = false
    let session: RuntimeSession
    var fallback: String?

    var body: some View {
        HStack(spacing: 5) {
            if session.isTroubled || session.connectionState == .connecting {
                Text(session.hostOffline ? String(localized: "Offline") : session.statusLabel)
                    .foregroundStyle(session.isTroubled ? theme.colors.caution : theme.colors.inkFaint)
                    .shimmer(session.connectionState == .connecting)
            } else if session.status == .reconnecting {
                Text("Reconnecting").foregroundStyle(theme.colors.caution).shimmer()
            } else if session.status == .closing {
                Text(session.statusLabel).foregroundStyle(theme.colors.inkFaint)
            } else {
                SessionActivityText(session: session, fallback: fallback, showsPlace: true,
                                    naming: session.leadingSummary(summaryFirst) != nil)
                    .foregroundStyle(session.activity == nil ? theme.colors.inkFaint : theme.colors.inkMuted)
            }
        }
        .lineLimit(1)
    }
}
