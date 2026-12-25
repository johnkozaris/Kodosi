import SwiftUI

public extension View {
    func sessionTile(radius: CGFloat = Radius.tile, selected: Bool = false, shown: Bool = true, fill: Color? = nil) -> some View {
        modifier(SessionTile(radius: radius, selected: selected, shown: shown, fill: fill))
    }
}

private struct SessionTile: ViewModifier {
    @Environment(\.theme) private var theme
    @Environment(\.chromeTheme) private var chrome
    let radius: CGFloat
    let selected: Bool
    let shown: Bool
    let fill: Color?

    func body(content: Content) -> some View {
        let shape = RoundedRectangle(cornerRadius: radius, style: .continuous)
        let ground = chrome ?? theme
        content
            .background {
                if shown {
                    shape.fill(fill ?? theme.colors.terminal)
                        .shadow(color: ground.colors.shadow.opacity(ground.isDark ? 0.5 : 0.14), radius: 10, x: 3, y: 6)
                }
            }
            .overlay {
                if shown {
                    shape.strokeBorder(selected ? theme.colors.accent.mix(with: theme.colors.hairline, by: 0.55) : theme.colors.hairline.opacity(0.7),
                                       lineWidth: selected ? 1 : 0.5)
                        .allowsHitTesting(false)
                }
            }
    }
}
