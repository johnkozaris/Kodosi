import KodosiBridge
import SwiftUI

public extension RuntimeSession {
    var isShared: Bool {
        projectId != nil || isOwner && !sharedWith.isEmpty
    }
}

public struct SessionCard<Detail: View, Accessory: View>: View {
    @Environment(\.theme) private var theme
    @AppStorage(SummaryFirst.storageKey) private var summaryFirst = false
    let session: RuntimeSession
    let rested: AgentMark.Activity
    let badged: Bool
    let muted: Bool
    let open: () -> Void
    let detail: Detail
    let accessory: Accessory

    public init(
        session: RuntimeSession, rested: AgentMark.Activity, badged: Bool = false, muted: Bool = false, open: @escaping () -> Void,
        @ContentBuilder detail: () -> Detail, @ContentBuilder accessory: () -> Accessory,
    ) {
        self.session = session
        self.rested = rested
        self.badged = badged
        self.muted = muted
        self.open = open
        self.detail = detail()
        self.accessory = accessory()
    }

    public var body: some View {
        Button(action: open) {
            HStack(spacing: 12) {
                AgentMark(session: session, size: 34, activity: session.mark(rested: rested))
                    .overlay(alignment: .bottomTrailing) {
                        if badged, session.isShared {
                            CardShareBadge(project: session.projectId).offset(x: 4, y: 4)
                        }
                    }
                VStack(alignment: .leading, spacing: 3) {
                    Text(session.leadingSummary(summaryFirst) ?? session.name).appTextStyle(.subhead)
                        .foregroundStyle(muted ? theme.colors.inkMuted : theme.colors.ink).lineLimit(1)
                    detail.appTextStyle(.footnote).foregroundStyle(theme.colors.inkMuted)
                }
                Spacer(minLength: 0)
                accessory
            }
            .padding(.horizontal, 14)
            #if os(iOS)
                .padding(.vertical, 10).frame(minHeight: 68)
            #else
                .frame(height: 68)
            #endif
        }
        .buttonStyle(CardButtonStyle(radius: Radius.lg))
        .accessibilityLabel { label in
            label
            if session.working {
                Text("Working", bundle: .module)
            }
        }
    }
}

private struct CardShareBadge: View {
    @Environment(\.theme) private var theme
    @Environment(\.cardFill) private var fill
    let project: String?

    var body: some View {
        ShareBadge(project: project, ring: fill ?? theme.colors.raised)
    }
}
