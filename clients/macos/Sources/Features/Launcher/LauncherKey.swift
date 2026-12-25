import KodosiDesign
import SwiftUI

/// The lists that the keys of the launcher open, one at a time.
enum LauncherMenu {
    case computer, folder, project, account, model, modes
}

extension Binding<LauncherMenu?> {
    func toggle(_ menu: LauncherMenu) {
        wrappedValue = wrappedValue == menu ? nil : menu
    }

    func shows(_ menu: LauncherMenu) -> Binding<Bool> {
        Binding<Bool> { wrappedValue == menu } set: { shown in
            if !shown, wrappedValue == menu { wrappedValue = nil }
        }
    }
}

/// A key that says what is chosen and opens the choices.
struct LauncherKey<Glyph: View, Accessory: View>: View {
    @Environment(\.theme) private var theme
    let title: String
    var value: String?
    /// It stands among words, so it shows its edge also while the pointer is elsewhere.
    var boxed = false
    var monospaced = false
    var maxWidth: CGFloat = 165
    var caution = false
    var loading = false
    let open: Bool
    let identifier: String
    let label: String
    var help: String?
    @ContentBuilder let glyph: Glyph
    @ContentBuilder let accessory: Accessory
    let action: () -> Void

    var body: some View {
        Button(action: action) {
            HStack(spacing: 6) {
                glyph.squash(trigger: title)
                MaxWidth(limit: maxWidth) {
                    Text(verbatim: title)
                        .appTextStyle(monospaced ? .monoCaption : .footnote)
                        .fontWeight(.medium)
                        .foregroundStyle(caution ? AnyShapeStyle(theme.colors.caution) : boxed ? AnyShapeStyle(theme.colors.ink) : AnyShapeStyle(.primary))
                        .lineLimit(1).truncationMode(.middle)
                        .contentTransition(.interpolate)
                        .shimmer(loading)
                }
                accessory
                Image(icon: .chevronDown)
                    .font(scaled: 8, weight: .bold)
                    .foregroundStyle(open ? theme.colors.accentStrong : theme.colors.inkFaint)
                    .rotationEffect(.degrees(open ? 180 : 0))
            }
        }
        .buttonStyle(.factKey(open: open, boxed: boxed))
        .animation(theme.motion.snappy, value: open)
        .animation(theme.motion.spring, value: title)
        .help(help ?? label)
        .accessibilityLabel(Text(verbatim: label))
        .accessibilityValue(Text(verbatim: value ?? title))
        .accessibilityAddTraits(open ? .isSelected : [])
        .accessibilityIdentifier(identifier)
    }
}

private struct MaxWidth: Layout {
    let limit: CGFloat

    func sizeThatFits(proposal: ProposedViewSize, subviews: Subviews, cache _: inout ()) -> CGSize {
        guard let child = subviews.first else { return .zero }
        let width = proposal.width.map { min($0, limit) } ?? limit
        return child.sizeThatFits(ProposedViewSize(width: width, height: proposal.height))
    }

    func placeSubviews(in bounds: CGRect, proposal _: ProposedViewSize, subviews: Subviews, cache _: inout ()) {
        subviews.first?.place(at: bounds.origin, proposal: ProposedViewSize(bounds.size))
    }
}
