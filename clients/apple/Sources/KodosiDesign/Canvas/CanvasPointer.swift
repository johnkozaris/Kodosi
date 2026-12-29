import KodosiBridge
import SwiftUI

public extension RuntimeSession {
    var pointerTint: Color {
        isDosi ? AppTheme.light.colors.accent : agent.tint(account: programAccount)
    }
}

private struct PointerSize {
    let scale: CGFloat
    let beside, below: CGPoint
    let line, start, end, font: CGFloat
    let arrowShadow, nameShadow: CGPoint

    static let agent = PointerSize(
        scale: 1, beside: CGPoint(x: 15.5, y: 21), below: CGPoint(x: 11, y: 30.5),
        line: 22, start: 12.5, end: 10, font: 12, arrowShadow: CGPoint(x: 1.9, y: 3.7), nameShadow: CGPoint(x: 1.2, y: 2.4),
    )
    static let person = PointerSize(
        scale: 0.66, beside: CGPoint(x: 10.5, y: 14.5), below: CGPoint(x: 7, y: 20),
        line: 19, start: 11, end: 9, font: 11, arrowShadow: CGPoint(x: 1.2, y: 2.4), nameShadow: CGPoint(x: 1, y: 2),
    )
}

struct CanvasPointer: View {
    @Environment(\.theme) private var theme
    let target: CGRect
    let viewport: CGSize
    var session: RuntimeSession?
    var person: BrowserWindow.Pointer?
    var clicks = 0
    var pressed = false
    var verified = false
    var note: String?
    @State private var released = 0

    var body: some View {
        let moving = !theme.motion.reduced
        let contact = moving && clicks != 0 && released != clicks
        let point = target.isEmpty
        let visible = target.intersection(CGRect(origin: .zero, size: viewport))
        if !visible.isNull {
            let metrics: PointerSize = session == nil ? .person : .agent
            let x = axis(visible.minX, visible.maxX, min(16, visible.width * 0.25), 28 * metrics.scale, viewport.width)
            let y = axis(visible.minY, visible.maxY, min(12, visible.height * 0.3), 47 * metrics.scale, viewport.height)
            let exact = point || contact || (moving && pressed)
            let tip = exact ? CGPoint(x: visible.midX, y: visible.midY) : CGPoint(x: x.at, y: y.at)
            let color = session?.pointerTint ?? person.map { PersonTint.color(for: $0.person) } ?? AppTheme.light.colors.accent
            PointerArt(
                tip: tip, box: point ? .zero : visible, pressure: contact ? 1 : 0,
                dx: x.sign, dy: y.sign, metrics: metrics, tint: color, session: session, name: session?.name ?? person?.name,
                verified: verified, note: note,
            )
            .frame(width: viewport.width, height: viewport.height)
            .animation(theme.motion.snappy, value: exact)
            .animation(theme.motion.snappy, value: contact)
            .accessibilityHidden(true).allowsHitTesting(false)
            .task(id: clicks) {
                guard contact else { return }
                try? await Task.sleep(for: .milliseconds(160))
                if !Task.isCancelled { released = clicks }
            }
        }
    }

    /// Keep the tip on the control. Turn the arrow over if the control is too close to an edge.
    private func axis(_ near: CGFloat, _ far: CGFloat, _ inset: CGFloat, _ room: CGFloat, _ size: CGFloat) -> (at: CGFloat, sign: CGFloat) {
        let at = min(far - inset, size - room)
        if at < near + inset, near + inset >= room { return (near + inset, -1) }
        return (max(at, 0), 1)
    }
}

@Animatable
private struct PointerArt: View {
    var tip: CGPoint
    var box: CGRect
    var pressure: CGFloat
    let dx: CGFloat
    let dy: CGFloat
    let metrics: PointerSize
    let tint: Color
    let session: RuntimeSession?
    let name: String?
    let verified: Bool
    let note: String?

    private static let arrow = Path { path in
        let a = CGPoint(x: -1.9, y: -3)
        let b = CGPoint(x: 31.3, y: 18.4)
        let c = CGPoint(x: 15, y: 22.9)
        let d = CGPoint(x: 4.1, y: 36.1)
        path.move(to: CGPoint(x: 1.1, y: 16.55))
        path.addArc(tangent1End: a, tangent2End: b, radius: 2.5)
        path.addArc(tangent1End: b, tangent2End: c, radius: 5)
        path.addArc(tangent1End: c, tangent2End: d, radius: 5.75)
        path.addArc(tangent1End: d, tangent2End: a, radius: 5)
        path.closeSubpath()
    }

    var body: some View {
        SwiftUI.Canvas { context, size in
            let arrow = Self.arrow.applying(CGAffineTransform(a: dx * metrics.scale, b: 0, c: 0, d: dy * metrics.scale, tx: tip.x, ty: tip.y))
            let hand = arrow.offsetBy(dx: 0.8 * pressure, dy: 1.7 * pressure)
            let shadow = GraphicsContext.Shading.color(.black.opacity(0.38))
            if !box.isEmpty {
                let edge = CGRect(origin: .zero, size: size).insetBy(dx: 2, dy: 2)
                let rect = box.insetBy(dx: -5.25, dy: -5.25).intersection(edge)
                let frame = Path(roundedRect: rect, cornerRadius: min(20, min(rect.width, rect.height) * 0.36))
                var layer = context
                layer.clip(to: hand.strokedPath(.init(lineWidth: 4)), options: .inverse)
                layer.stroke(frame.offsetBy(dx: 0.8, dy: 1.6), with: shadow, lineWidth: 2.5)
                let press = 1 - pressure * 0.015
                layer.translateBy(x: rect.midX * (1 - press), y: rect.midY * (1 - press))
                layer.scaleBy(x: press, y: press)
                layer.stroke(frame, with: .color(tint), lineWidth: 2.5)
            }
            context.fill(arrow.offsetBy(dx: metrics.arrowShadow.x, dy: metrics.arrowShadow.y), with: shadow)
            if let text = context.resolveSymbol(id: 1) {
                let rect = label(text.size, in: size)
                let tag = Path(roundedRect: rect, cornerRadius: min(11, rect.height / 2))
                context.fill(tag.offsetBy(dx: metrics.nameShadow.x, dy: metrics.nameShadow.y), with: shadow)
                solid(tag, in: context)
                var clipped = context
                clipped.clip(to: tag)
                clipped.fill(arrow.offsetBy(dx: 1.5, dy: 2.9), with: .color(.black.opacity(0.32)))
                context.draw(text, in: rect)
            }
            solid(hand, in: context)
            if let logo = context.resolveSymbol(id: 2) {
                context.draw(logo, at: CGPoint(x: tip.x + dx * 9.7 + 0.8 * pressure, y: tip.y + dy * 14.9 + 1.7 * pressure))
            }
        } symbols: {
            if let name {
                VStack(alignment: .leading, spacing: 0) {
                    HStack(spacing: 4) {
                        Text(verbatim: name).font(scaled: metrics.font, weight: .semibold).lineLimit(1)
                        if verified { Image(icon: .check).font(.system(size: 10, weight: .bold)) }
                    }
                    .frame(height: metrics.line)
                    if let note {
                        Text(verbatim: note).font(scaled: 11.5).lineLimit(3)
                            .frame(width: 160, alignment: .leading).fixedSize(horizontal: false, vertical: true).padding(.bottom, 3)
                    }
                }
                .frame(maxWidth: verified ? 174 : 160, alignment: .leading).fixedSize()
                .padding(.leading, metrics.start).padding(.trailing, metrics.end)
                .foregroundStyle(.white).tag(1)
            }
            if let session {
                Group {
                    if session.isDosi {
                        HStack(spacing: 1.7) {
                            Ellipse().frame(width: 3.7, height: 5.8)
                            Ellipse().frame(width: 3.7, height: 5.8)
                        }
                    } else if let asset = session.agent.asset {
                        Image(asset, bundle: .module).renderingMode(.template).resizable().scaledToFit().frame(width: 12.5, height: 12.5)
                    } else {
                        Image(icon: .prompt).font(.system(size: 12))
                    }
                }.foregroundStyle(.white).tag(2)
            }
        }
    }

    private func label(_ size: CGSize, in view: CGSize) -> CGRect {
        var x = tip.x + dx * metrics.beside.x - (dx < 0 ? size.width : 0)
        var y = tip.y + dy * metrics.beside.y - (dy < 0 ? size.height : 0)
        if x < 4 || x + size.width > view.width - 4 {
            x = tip.x + dx * metrics.below.x - (dx > 0 ? size.width : 0)
            y = tip.y + dy * metrics.below.y - (dy < 0 ? size.height : 0)
        }
        let origin = CGPoint(x: max(4, min(x, view.width - 4 - size.width)), y: max(4, min(y, view.height - 4 - size.height)))
        return CGRect(origin: origin, size: size)
    }

    private func solid(_ shape: Path, in context: GraphicsContext) {
        context.fill(shape, with: .color(tint))
        var layer = context
        layer.clip(to: shape)
        for (offset, ink) in [(CGFloat(1), Color.white.opacity(0.24)), (-1, Color.black.opacity(0.2))] {
            var edge = shape
            edge.addPath(shape.offsetBy(dx: offset, dy: offset))
            layer.fill(edge, with: .color(ink), style: FillStyle(eoFill: true))
        }
    }
}
