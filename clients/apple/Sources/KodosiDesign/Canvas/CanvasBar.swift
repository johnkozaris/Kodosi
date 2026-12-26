import SwiftUI

/// The sizes of the keys in a canvas's bars.
enum CanvasBar {
    #if os(iOS)
        static let key: CGFloat = 40
        static let close: CGFloat = 22
    #else
        static let key: CGFloat = 26
        static let close: CGFloat = 16
    #endif
}

public extension EnvironmentValues {
    /// On a phone on its side the keyboard leaves room only for what the person writes, so the bars above that go.
    @Entry var lowCanvas = false
}

struct RemoveKey: View {
    @Environment(\.theme) private var theme
    let size: CGFloat
    var title = String(localized: "Remove from Canvas", bundle: .module)
    let identifier: String
    var onCard = false
    var inTab = false
    let action: () -> Void
    @State private var hovered = false

    var body: some View {
        Button(action: action) {
            let face = Image(icon: .close).font(.system(size: size * 0.5, weight: .bold))
                .foregroundStyle(hovered ? theme.colors.ink : theme.colors.inkMuted)
                .frame(width: size, height: size)
                .background(theme.colors.ink.opacity(hovered ? 0.14 : 0.08), in: Circle())
            if inTab {
                face.frame(width: 44, height: 44).contentShape(Rectangle())
            } else if onCard {
                face.contentShape(Circle())
            } else {
                #if os(iOS)
                    face.touchTarget(Circle(), reach: 6)
                #else
                    face.contentShape(Circle().inset(by: min(0, (size - 24) / 2)))
                #endif
            }
        }
        .buttonStyle(PressScaleStyle(scale: 0.88))
        .onHover { hovered = $0 }
        .help(title)
        .accessibilityLabel(Text(title))
        .accessibilityIdentifier(identifier)
    }
}
