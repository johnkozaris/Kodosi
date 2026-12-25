import KodosiDesign
import SwiftUI

struct SessionGone: View {
    let back: () -> Void

    var body: some View {
        SessionStateCard(symbol: .boltOff, title: String(localized: "This session is no longer available.")) {
            Button("Back to sessions", action: back)
                .buttonStyle(.kodosi(.secondary))
                .accessibilityIdentifier("terminal.ended.back")
        }
        .accessibilityIdentifier("terminal.state.ended")
    }
}

struct TerminalSizeNote: View {
    @Environment(\.theme) private var theme
    @Environment(\.dynamicTypeSize) private var typeSize
    @ScaledMetric(relativeTo: .footnote) private var glyph: CGFloat = 12
    let note: String
    let resize: () -> Void

    var body: some View {
        let wraps = typeSize.isAccessibilitySize
        let layout = wraps ? AnyLayout(VStackLayout(alignment: .leading, spacing: 8)) : AnyLayout(HStackLayout(spacing: 10))
        layout {
            HStack(spacing: 10) {
                Image(icon: .expand)
                    .font(.system(size: glyph, weight: .semibold))
                    .foregroundStyle(theme.colors.caution)
                Text(note)
                    .appTextStyle(.footnote)
                    .foregroundStyle(theme.colors.ink)
                    .fixedSize(horizontal: false, vertical: true)
            }
            if !wraps {
                Spacer(minLength: 4)
            }
            Button("Resize here", action: resize)
                .buttonStyle(.kodosi(.tinted, size: .small))
                .accessibilityIdentifier("terminal.sizeNote.resize")
        }
        .padding(.leading, 14)
        .padding(.trailing, wraps ? 14 : 6)
        .padding(.vertical, wraps ? 10 : 6)
        .raised(Radius.lg, fill: theme.colors.lifted, elevation: .floating)
        .accessibilityElement(children: .contain)
        .accessibilityIdentifier("terminal.sizeNote")
    }
}
