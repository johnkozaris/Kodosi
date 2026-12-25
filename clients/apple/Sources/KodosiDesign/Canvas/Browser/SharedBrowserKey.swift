import SwiftUI

struct SharedBrowserKey: View {
    @Environment(\.theme) private var theme
    let height: CGFloat
    @State private var explaining = false

    static var explanation: String {
        String(localized: "This session is shared, so its browser has its own sign-ins, apart from yours. Everyone in the session uses them.",
               bundle: .module)
    }

    var body: some View {
        Button { explaining.toggle() } label: {
            HStack(spacing: 4) {
                Image(icon: .shared.fill).font(scaled: 9, weight: .semibold)
                Text("Shared", bundle: .module)
            }
            .appTextStyle(.footnote).fontWeight(.medium).foregroundStyle(theme.colors.inkMuted)
            .padding(.horizontal, 9).frame(height: height)
            .background(Capsule().fill(theme.colors.ink.opacity(0.06)))
            .contentShape(Capsule())
        }
        .buttonStyle(PressScaleStyle())
        .help(Self.explanation)
        .popover(isPresented: $explaining) {
            Text(Self.explanation).appTextStyle(.footnote).foregroundStyle(theme.colors.ink)
                .fixedSize(horizontal: false, vertical: true).frame(width: 260).padding(14)
                .presentationCompactAdaptation(.popover)
        }
        .accessibilityLabel(Text("Shared", bundle: .module))
        .accessibilityHint(Text(Self.explanation))
        .accessibilityIdentifier("canvas.browser.shared")
    }
}
