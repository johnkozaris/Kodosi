import KodosiDesign
import KodosiTerminal
import SwiftUI

/// How the terminals look with the settings as they stand.
public struct TerminalPreview: View {
    private struct Look: Equatable {
        let family: String
        let size: CGFloat
        let lineHeight: Double
        let cursor: TerminalCursorStyle
        let blinks: Bool
    }

    @Environment(\.theme) private var theme
    @Environment(\.chromeTheme) private var chrome
    private let look: Look

    public init(family: String, size: CGFloat, lineHeight: Double = 1, cursor: TerminalCursorStyle = .block, blinks: Bool = true) {
        look = Look(family: family, size: size, lineHeight: lineHeight, cursor: cursor, blinks: blinks)
    }

    private var font: Font {
        TerminalStyle.installedFamily(look.family).map { .custom($0, size: look.size) }
            ?? .system(size: look.size, design: .monospaced)
    }

    private var ink: Color {
        color(palette.foreground)
    }

    private var path: Color {
        color(palette.ansiColors[6])
    }

    private var palette: TerminalPalette {
        theme.isDark ? .dark : .light
    }

    private func color(_ digits: String) -> Color {
        hex(UInt32(digits, radix: 16) ?? 0)
    }

    public var body: some View {
        let size = look.size
        let ground = chrome ?? theme
        VStack(alignment: .leading, spacing: max(0, (look.lineHeight - 1) * size)) {
            HStack(spacing: size * 0.5) {
                Text(verbatim: "~/kodosi").foregroundStyle(path)
                Text(verbatim: "❯").foregroundStyle(theme.colors.accent)
                Text(verbatim: "claude").foregroundStyle(ink)
            }
            Text(verbatim: "✳ Welcome back. What are we building?").foregroundStyle(hex(0xD97757))
            HStack(spacing: size * 0.5) {
                Text(verbatim: "~/kodosi").foregroundStyle(path)
                Text(verbatim: "❯").foregroundStyle(theme.colors.accent)
                cursor
            }
        }
        .font(font)
        .lineLimit(1)
        .padding(18)
        .frame(maxWidth: .infinity, minHeight: 128, alignment: .topLeading)
        .background(theme.colors.terminal, in: RoundedRectangle(cornerRadius: Radius.lg, style: .continuous))
        .overlay { RoundedRectangle(cornerRadius: Radius.lg, style: .continuous).strokeBorder(theme.colors.hairline.opacity(0.7), lineWidth: 0.5) }
        .shadow(color: ground.colors.shadow.opacity(ground.isDark ? 0.45 : 0.14), radius: 12, x: 3, y: 8)
        .animation(theme.motion.spring, value: look)
        .accessibilityElement(children: .ignore).accessibilityLabel(Text("Terminal preview"))
    }

    @ContentBuilder
    private var cursor: some View {
        let size = look.size
        switch look.cursor {
        case .block: CursorBlock(width: size * 0.6, height: size * 1.15, blinks: look.blinks).id(look.blinks)
        case .bar: CursorBlock(width: 2, height: size * 1.15, blinks: look.blinks).id(look.blinks)
        case .underline:
            CursorBlock(width: size * 0.6, height: 2, blinks: look.blinks).id(look.blinks)
                .frame(height: size * 1.15, alignment: .bottom)
        }
    }
}
