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

/// A question that waits for this person: who asks, with the answers beside it or below.
public struct AnswerCard<Identity: View, Keys: View>: View {
    @Environment(\.theme) private var theme
    let widest: CGFloat?
    let identity: Identity
    let keys: (Bool) -> Keys

    public init(
        widest: CGFloat? = nil, @ContentBuilder identity: () -> Identity, @ContentBuilder keys: @escaping (_ stacked: Bool) -> Keys,
    ) {
        self.widest = widest
        self.identity = identity()
        self.keys = keys
    }

    public var body: some View {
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
