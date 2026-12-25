import KodosiBridge
import SwiftUI

public struct StatusSign: View {
    public typealias Form = SessionSign

    @Environment(\.theme) private var theme
    public let form: Form
    public var size: CGFloat = 11
    public var backing: Color?

    public init(form: Form, size: CGFloat = 11, backing: Color? = nil) {
        self.form = form
        self.size = size
        self.backing = backing
    }

    public var body: some View {
        ZStack {
            if let backing {
                Circle().fill(backing)
            }
            glyph.id(form).transition(.asymmetric(insertion: .scale(scale: 0.6).combined(with: .opacity), removal: .opacity))
        }
        .frame(width: size + 5, height: size + 5)
        .alignmentGuide(.firstTextBaseline) { $0[VerticalAlignment.center] + size * 0.36 }
        .alignmentGuide(.lastTextBaseline) { $0[VerticalAlignment.center] + size * 0.36 }
        .animation(theme.motion.snappy, value: form)
        .accessibilityElement()
        .accessibilityLabel(Text(form.label))
        .tip(verbatim: form.label)
    }

    @ContentBuilder
    private var glyph: some View {
        switch form {
        case .changed:
            BreathingDot(color: theme.colors.accent, size: size * 0.62)
        case .hand:
            symbol(.wave.fill, theme.colors.accent)
                .symbolEffect(.wiggle.byLayer, options: .nonRepeating, isActive: !theme.motion.reduced)
        case .question:
            symbol(.ask.fill, theme.colors.accent)
        case .key:
            symbol(.key.fill, theme.colors.accent)
        case .done:
            DrawnCheck(lineWidth: max(1.5, size * 0.17)).frame(width: size, height: size)
        case .failed:
            symbol(.warning.fill, theme.colors.caution)
        }
    }

    private func symbol(_ name: KodosiIcon, _ color: Color) -> some View {
        Image(icon: name).font(.system(size: size, weight: .semibold)).foregroundStyle(color)
    }
}

private struct DrawnCheck: View {
    @Environment(\.theme) private var theme
    @State private var drawn = false
    let lineWidth: CGFloat

    var body: some View {
        CheckStroke().trim(from: 0, to: drawn ? 1 : 0)
            .stroke(theme.colors.ready, style: StrokeStyle(lineWidth: lineWidth, lineCap: .round, lineJoin: .round))
            .onAppear {
                withAnimation(theme.motion.fade?.delay(0.1)) { drawn = true }
            }
    }
}

struct CheckStroke: Shape {
    func path(in rect: CGRect) -> Path {
        let unit = min(rect.width, rect.height) / 24
        func point(_ x: CGFloat, _ y: CGFloat) -> CGPoint {
            CGPoint(x: rect.minX + x * unit, y: rect.minY + y * unit)
        }
        var path = Path()
        path.move(to: point(4.6, 12.8))
        path.addLine(to: point(9.6, 17.6))
        path.addLine(to: point(19.4, 6.8))
        return path
    }
}
