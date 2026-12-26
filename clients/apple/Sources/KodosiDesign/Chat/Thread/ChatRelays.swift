import KodosiBridge
import SwiftUI

extension [ChatPeer] {
    func peer(sessionId: String? = nil, named name: String) -> ChatPeer? {
        if let sessionId { return first { $0.terminal == sessionId } }
        guard !name.isEmpty else { return nil }
        var match: ChatPeer?
        for peer in self where peer.name.caseInsensitiveCompare(name) == .orderedSame {
            guard match == nil else { return nil }
            match = peer
        }
        return match
    }
}

struct ChatSessionOpener {
    let open: (String) -> Void
}

extension EnvironmentValues {
    @Entry var chatSessionOpener: ChatSessionOpener?
}

struct ChatRelayMessage: View {
    @Environment(\.theme) private var theme
    @Environment(\.chatSessionOpener) private var opener
    let said: ChatSaid
    let relay: ChatRelay
    let targets: [MentionTarget]
    let peers: [ChatPeer]
    let time: Date?

    private var isAgent: Bool {
        !relay.agentLabel.isEmpty || !relay.agent.isEmpty
    }

    private var agentKind: AgentKind {
        AgentKind(program: relay.agent.isEmpty ? relay.agentLabel : relay.agent)
    }

    private var stripeColor: Color {
        if isAgent {
            return agentKind.tint(account: nil)
        }
        if !relay.project.isEmpty {
            return theme.colors.accent
        }
        return theme.colors.hairline
    }

    var body: some View {
        HStack(spacing: 0) {
            Spacer(minLength: 36)
            VStack(alignment: .trailing, spacing: 5) {
                eyebrow
                card
                if !said.pictures.isEmpty {
                    MessagePictures(pictures: said.pictures)
                }
                if !said.files.isEmpty {
                    MessageFiles(files: said.files.map(\.name))
                }
            }
        }
        .accessibilityElement(children: .contain)
        .accessibilityIdentifier("chat.relay")
    }

    private var eyebrow: some View {
        FlowLayout(spacing: 6, trailing: true) {
            if isAgent {
                Text(
                    relay.person.isEmpty
                        ? String(localized: "Sent by your", bundle: .module)
                        : String(localized: "Sent by \(relay.person)’s", bundle: .module),
                )
                .appTextStyle(.caption).foregroundStyle(theme.colors.inkFaint)
                if !relay.session.isEmpty {
                    sessionChip
                } else {
                    HStack(spacing: 5) {
                        AgentMark(kind: agentKind, size: 13)
                        Text(verbatim: relay.agentLabel.isEmpty ? agentKind.label : relay.agentLabel)
                            .appTextStyle(.caption).fontWeight(.semibold).foregroundStyle(theme.colors.ink).lineLimit(1)
                    }
                    .padding(.horizontal, 8).controlHeight(22)
                    .raisedCapsule(fill: theme.colors.raised)
                }
            } else if relay.count <= 1 {
                Text("Sent by", bundle: .module)
                    .appTextStyle(.caption).foregroundStyle(theme.colors.inkFaint)
                HStack(spacing: 5) {
                    PersonAvatar(name: relay.person, key: relay.person, size: 15).accessibilityHidden(true)
                    Text(verbatim: relay.person).appTextStyle(.caption).fontWeight(.semibold)
                        .foregroundStyle(theme.colors.ink).lineLimit(1)
                }
            } else {
                Text("Sent by", bundle: .module)
                    .appTextStyle(.caption).foregroundStyle(theme.colors.inkFaint)
            }
            if !relay.project.isEmpty {
                HStack(spacing: 5) {
                    ProjectSigil(key: relay.project, size: 13)
                    Text(verbatim: relay.project).appTextStyle(.caption).foregroundStyle(theme.colors.inkMuted)
                        .lineLimit(1)
                }
                .padding(.horizontal, 8).controlHeight(22)
                .raisedCapsule(fill: theme.colors.raised)
            }
            if let time {
                MessageTime(date: time)
            }
        }
    }

    @ContentBuilder
    private var sessionChip: some View {
        let peer = peers.peer(sessionId: relay.sessionId, named: relay.session)
        let content = HStack(spacing: 5) {
            AgentMark(kind: agentKind, size: 13)
            Text(verbatim: relay.session).appTextStyle(.caption).fontWeight(.semibold)
                .foregroundStyle(theme.colors.ink).lineLimit(1)
            if peer != nil, opener != nil {
                Image(icon: .open).font(mac: 8.5, ios: .caption2).foregroundStyle(theme.colors.inkFaint)
            }
        }
        .padding(.horizontal, 8).controlHeight(22)
        .raisedCapsule(fill: theme.colors.raised)
        if let peer, let opener {
            Button { opener.open(peer.terminal) } label: { content.touchTarget(Capsule()) }
                .buttonStyle(.plain)
                .accessibilityIdentifier("chat.relay.session")
        } else {
            content
        }
    }

    private var card: some View {
        VStack(alignment: .leading, spacing: 4) {
            if relay.count > 1 {
                Text("\(relay.count) messages in \(relay.project)", bundle: .module)
                    .appTextStyle(.body).fontWeight(.medium).foregroundStyle(theme.colors.ink)
                if !relay.person.isEmpty {
                    Text(verbatim: relay.person).appTextStyle(.footnote).foregroundStyle(theme.colors.inkMuted)
                }
            } else if !said.text.isEmpty {
                MessageText(text: said.text, targets: targets)
                    .appTextStyle(.body).lineSpacing(2).foregroundStyle(theme.colors.ink).messageTextSelection()
            }
        }
        .padding(.leading, 12).padding(.trailing, 15).padding(.vertical, 8)
        .background { RaisedBackground(shape: BubbleShape(), fill: theme.colors.raised, elevation: .resting) }
        .overlay(alignment: .trailing) {
            RoundedRectangle(cornerRadius: 1.5, style: .continuous)
                .fill(stripeColor)
                .frame(width: 3)
                .padding(.vertical, 8)
                .padding(.trailing, 4)
        }
    }
}

struct ChatOtherPerson: View {
    @Environment(\.theme) private var theme
    let said: ChatSaid
    let fromNote: FromNoteLine?
    let targets: [MentionTarget]
    let person: ChatPerson
    let time: Date?

    var body: some View {
        HStack(spacing: 0) {
            Spacer(minLength: 48)
            VStack(alignment: .trailing, spacing: 5) {
                HStack(spacing: 5) {
                    Text("Sent by", bundle: .module).appTextStyle(.caption).foregroundStyle(theme.colors.inkFaint)
                    PersonAvatar(name: person.name, key: person.id, size: 15).accessibilityHidden(true)
                    Text(verbatim: person.name).appTextStyle(.caption).fontWeight(.semibold)
                        .foregroundStyle(theme.colors.inkMuted).lineLimit(1)
                    if let time {
                        MessageTime(date: time)
                    }
                }
                if !said.pictures.isEmpty {
                    MessagePictures(pictures: said.pictures)
                }
                if let handoff = said.handoff {
                    ChatHandOffLine(handoff: handoff)
                        .padding(.horizontal, 12).padding(.vertical, 8)
                        .background { RaisedBackground(shape: BubbleShape(), fill: theme.colors.raised, elevation: .resting) }
                } else if !said.text.isEmpty || fromNote != nil {
                    VStack(alignment: .leading, spacing: 6) {
                        if !said.text.isEmpty {
                            MessageText(text: said.text, targets: targets)
                                .appTextStyle(.body).lineSpacing(2).foregroundStyle(theme.colors.ink).messageTextSelection()
                        }
                        fromNote
                    }
                    .padding(.horizontal, 12).padding(.vertical, 8)
                    .background { RaisedBackground(shape: BubbleShape(), fill: theme.colors.raised, elevation: .resting) }
                }
                if !said.files.isEmpty {
                    MessageFiles(files: said.files.map(\.name))
                }
            }
        }
    }
}

struct ChatHandOffLine: View {
    @Environment(\.theme) private var theme
    let handoff: ChatMention
    var style: AppTextStyle = .body

    var body: some View {
        HStack(alignment: .center, spacing: 7) {
            AgentMark(kind: AgentKind(program: handoff.agent), size: style == .body ? 18 : 15).accessibilityHidden(true)
            Text("Hand-off from \(Text(verbatim: handoff.name).fontWeight(.semibold))", bundle: .module)
                .appTextStyle(style).foregroundStyle(theme.colors.ink).lineLimit(2)
        }
        .accessibilityElement(children: .combine)
    }
}

extension ChatSaid {
    func targets(in peers: [ChatPeer]) -> [MentionTarget] {
        mentions.map { mention in
            MentionTarget(
                id: peers.peer(named: mention.name)?.terminal ?? "", name: mention.name,
                kind: .terminal(AgentKind(program: mention.agent)),
            )
        }
    }
}
