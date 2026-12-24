import KodosiBridge
import SwiftUI

public extension EnvironmentValues {
    @Entry var cardFill: Color?
}

public struct CardButtonStyle: ButtonStyle {
    let radius: CGFloat
    let rise: CGFloat

    public init(radius: CGFloat, rise: CGFloat = 1) {
        self.radius = radius
        self.rise = rise
    }

    public func makeBody(configuration: Configuration) -> some View {
        CardFace(label: configuration.label, pressed: configuration.isPressed, radius: radius, rise: rise)
    }
}

private struct CardFace<Label: View>: View {
    @Environment(\.theme) private var theme
    @State private var hovered = false
    let label: Label
    let pressed: Bool
    let radius: CGFloat
    let rise: CGFloat

    private var lit: Bool {
        #if os(iOS)
            hovered || pressed
        #else
            hovered
        #endif
    }

    var body: some View {
        let fill = lit ? theme.colors.lifted : theme.colors.raised
        label
            .environment(\.cardFill, fill)
            .raised(radius, fill: fill, elevation: lit ? .lifted : .resting)
            .offset(y: lit ? -rise : 0)
            .environment(\.bezelPressed, pressed)
            .scaleEffect(pressed ? 0.98 : 1)
            .animation(theme.motion.snappy, value: pressed)
            .onHover { hovered = $0 }
            .animation(theme.motion.hover, value: hovered)
    }
}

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

public struct InvitationCard: View {
    @Environment(\.theme) private var theme
    let invitation: ProjectInvitationEntry
    let joining: Bool
    let identifier: String
    let decline: () -> Void
    let join: () -> Void

    public init(
        invitation: ProjectInvitationEntry, joining: Bool = false, identifier: String, decline: @escaping () -> Void,
        join: @escaping () -> Void,
    ) {
        self.invitation = invitation
        self.joining = joining
        self.identifier = identifier
        self.decline = decline
        self.join = join
    }

    public var body: some View {
        AnswerCard {
            identity
        } keys: { stacked in
            if stacked {
                joinKey(wide: true)
                declineKey(wide: true)
            } else {
                declineKey(wide: false)
                joinKey(wide: false)
            }
        }
    }

    private var identity: some View {
        HStack(spacing: 14) {
            ProjectSigil(key: invitation.projectId, size: 40)
            VStack(alignment: .leading, spacing: 2) {
                Text(invitation.projectName).appTextStyle(.headline).foregroundStyle(theme.colors.ink)
                Text("\(invitation.inviterName) invited you", bundle: .module).appTextStyle(.footnote).foregroundStyle(theme.colors.inkMuted)
            }
        }
    }

    private func declineKey(wide: Bool) -> some View {
        Button(action: decline) { Text("Not now", bundle: .module).frame(maxWidth: wide ? .infinity : nil) }
            .buttonStyle(.kodosi(.ghost))
            .accessibilityIdentifier("\(identifier).decline")
    }

    private func joinKey(wide: Bool) -> some View {
        Button(action: join) {
            Text(joining ? "Joining…" : "Join", bundle: .module).shimmer(joining).frame(maxWidth: wide ? .infinity : nil)
        }
        .buttonStyle(.kodosi(.primary))
        .accessibilityIdentifier("\(identifier).join")
    }
}

/// A question that waits for this person: who asks, with the answers beside it or below.
struct AnswerCard<Identity: View, Keys: View>: View {
    @Environment(\.theme) private var theme
    let widest: CGFloat?
    let identity: Identity
    let keys: (Bool) -> Keys

    init(widest: CGFloat? = nil, @ContentBuilder identity: () -> Identity, @ContentBuilder keys: @escaping (_ stacked: Bool) -> Keys) {
        self.widest = widest
        self.identity = identity()
        self.keys = keys
    }

    var body: some View {
        ViewThatFits(in: .horizontal) {
            HStack(spacing: 14) {
                identity
                Spacer()
                keys(false)
            }
            VStack(alignment: .leading, spacing: 12) {
                identity.frame(idealWidth: 0, maxWidth: .infinity, alignment: .leading)
                HStack(spacing: 8) {
                    Spacer()
                    keys(false)
                }
            }
            VStack(alignment: .leading, spacing: 12) {
                identity
                VStack(spacing: 8) { keys(true) }
            }
        }
        .padding(14).frame(maxWidth: widest)
        .raised(Radius.xl)
        .overlay { RoundedRectangle(cornerRadius: Radius.xl, style: .continuous).strokeBorder(theme.colors.accent.opacity(0.6), lineWidth: 1.5) }
    }
}
