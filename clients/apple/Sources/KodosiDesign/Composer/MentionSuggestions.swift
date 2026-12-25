import KodosiBridge
import SwiftUI

public struct MentionSuggestions: View {
    #if os(iOS)
        private static let face: CGFloat = 26
        private static let spacing: CGFloat = 10
        private static let inset: CGFloat = 10
        private static let height: CGFloat = 44
        private static let returnGlyph: CGFloat = 10
    #else
        private static let face: CGFloat = 22
        private static let spacing: CGFloat = 9
        private static let inset: CGFloat = 8
        private static let height: CGFloat = 32
        private static let returnGlyph: CGFloat = 9
    #endif

    @Environment(\.theme) private var theme
    @Namespace private var pill
    let suggestions: [MentionTarget]
    let highlighted: MentionTarget?
    let identifier: String
    let pick: (MentionTarget) -> Void
    let handOff: ((MentionTarget) -> Void)?

    public init(
        suggestions: [MentionTarget], highlighted: MentionTarget?, identifier: String, pick: @escaping (MentionTarget) -> Void,
        handOff: ((MentionTarget) -> Void)? = nil,
    ) {
        self.suggestions = suggestions
        self.highlighted = highlighted
        self.identifier = identifier
        self.pick = pick
        self.handOff = handOff
    }

    public var body: some View {
        ScrollViewReader { proxy in
            ComposerChoices {
                VStack(spacing: 1) {
                    ForEach(suggestions) { target in
                        Button { pick(target) } label: { row(target, highlighted: target.id == highlighted?.id) }
                            .buttonStyle(PressScaleStyle(scale: 0.98))
                            .modifier(HandOffChoice(target: target, pick: pick, handOff: handOff))
                            .accessibilityIdentifier("\(identifier).\(AccessibilityIdentifier.token(target.id))")
                    }
                }
                .animation(theme.motion.snappy, value: highlighted?.id)
                .padding(5)
            }
            .onChange(of: highlighted?.id) { _, id in
                if let id { proxy.scrollTo(id) }
            }
        }
        .raised(Radius.lg, fill: theme.colors.lifted, elevation: .lifted)
        .transition(.scale(scale: 0.96, anchor: .bottomLeading).combined(with: .opacity))
    }

    private func row(_ target: MentionTarget, highlighted: Bool) -> some View {
        HStack(spacing: Self.spacing) {
            switch target.kind {
            case .person: PersonAvatar(name: target.name, key: target.id, size: Self.face)
            case let .terminal(kind): AgentMark(kind: kind, size: Self.face)
            }
            Text(target.name).appTextStyle(.body).fontWeight(.medium).foregroundStyle(theme.colors.ink)
                .lineLimit(1).layoutPriority(1)
            if let detail = target.detail {
                Text(detail).appTextStyle(.caption).fontWeight(.regular).foregroundStyle(theme.colors.inkFaint)
                    .lineLimit(1).truncationMode(.middle)
            }
            Spacer(minLength: 4)
            if highlighted {
                Image(icon: .return).font(scaled: Self.returnGlyph, weight: .bold).foregroundStyle(theme.colors.inkFaint)
            }
        }
        .padding(.horizontal, Self.inset)
        .frame(minHeight: Self.height)
        .background {
            if highlighted {
                SelectionPill(namespace: pill, radius: Radius.lg - 5)
            }
        }
        .contentShape(Rectangle())
    }
}

public enum MentionSymbol {
    public static let mention = KodosiIcon.at
    public static let handOff = KodosiIcon.turn
}

private struct HandOffChoice: ViewModifier {
    let target: MentionTarget
    let pick: (MentionTarget) -> Void
    let handOff: ((MentionTarget) -> Void)?

    func body(content: Content) -> some View {
        if let handOff {
            content
                .accessibilityAction(named: Text("Hand off", bundle: .module)) { handOff(target) }
            #if os(iOS)
                .contextMenu {
                    Button { pick(target) } label: {
                        Label { Text("Mention", bundle: .module) } icon: { Image(icon: MentionSymbol.mention) }
                    }
                    Button { handOff(target) } label: {
                        Label { Text("Hand off", bundle: .module) } icon: { Image(icon: MentionSymbol.handOff) }
                    }
                }
            #endif
        } else {
            content
        }
    }
}
