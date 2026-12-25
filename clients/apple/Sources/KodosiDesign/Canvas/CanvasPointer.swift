import SwiftUI

private struct ArrowShape: Shape {
    func path(in rect: CGRect) -> Path {
        let p = { (x: CGFloat, y: CGFloat) in CGPoint(x: rect.minX + x * rect.width / 16, y: rect.minY + y * rect.height / 21) }
        var path = Path()
        path.move(to: p(0, 0))
        path.addLine(to: p(0.7, 15.3))
        path.addQuadCurve(to: p(2.6, 16.1), control: p(0.8, 17.6))
        path.addLine(to: p(5.7, 13.5))
        path.addLine(to: p(8.6, 19.7))
        path.addQuadCurve(to: p(10.6, 20.4), control: p(9.2, 21.1))
        path.addLine(to: p(12.5, 19.5))
        path.addQuadCurve(to: p(13.2, 17.5), control: p(13.9, 18.9))
        path.addLine(to: p(10.3, 11.6))
        path.addLine(to: p(14.8, 11.4))
        path.addQuadCurve(to: p(15.1, 9.6), control: p(17.2, 11.3))
        path.closeSubpath()
        path.move(to: p(5.7, 13.5))
        path.addQuadCurve(to: p(10.3, 11.6), control: p(7.6, 11.7))
        return path
    }
}

private struct FocusCorners: Shape {
    func path(in rect: CGRect) -> Path {
        let w = min(rect.width / 3, 12)
        let h = min(rect.height / 3, 12)
        let radius = min(Radius.xs, w, h)
        var path = Path()
        for dx: CGFloat in [-1, 1] {
            for dy: CGFloat in [-1, 1] {
                let x = dx > 0 ? rect.minX : rect.maxX
                let y = dy > 0 ? rect.minY : rect.maxY
                path.move(to: CGPoint(x: x + w * dx, y: y))
                path.addLine(to: CGPoint(x: x + radius * dx, y: y))
                path.addQuadCurve(to: CGPoint(x: x, y: y + radius * dy), control: CGPoint(x: x, y: y))
                path.addLine(to: CGPoint(x: x, y: y + h * dy))
            }
        }
        return path
    }
}

private struct PointerPlacement {
    let viewport: CGSize
    let box: CGRect
    let tip: CGPoint
    let left: Bool
    let up: Bool

    init(target: CGRect, viewport: CGSize, pointing: Bool) {
        self.viewport = viewport
        let bounds = CGRect(origin: .zero, size: viewport).insetBy(dx: 2, dy: 2)
        box = min(target.width, target.height) > 4 ? target.insetBy(dx: -4, dy: -4).intersection(bounds) : .null
        var point = CGPoint(x: target.midX, y: target.midY)
        if pointing, !box.isEmpty {
            let below = viewport.height - box.maxY >= 30
            let above = !below && box.minY >= 30
            point.x = viewport.width - box.maxX >= 26 ? box.maxX : box.minX >= 26 ? box.minX : box.midX
            point.y = below ? box.maxY : above ? box.minY : box.midY
        }
        tip = point
        left = (pointing && !box.isEmpty && point.x == box.minX) || point.x + 22 > viewport.width
        up = (pointing && !box.isEmpty && point.y == box.minY) || point.y + 24 > viewport.height
    }

    func badge(_ size: CGSize) -> CGSize {
        let right = max(tip.x + 19, box.isEmpty ? 0 : box.maxX + 7)
        let before = min(tip.x - 19, box.isEmpty ? viewport.width : box.minX - 7) - size.width
        var x = right
        var y = tip.y + (up ? -11 : 11) - size.height / 2
        if (left && before >= 4) || right + size.width > viewport.width - 4 {
            x = before
            if before < 4 {
                x = tip.x - size.width / 2
                let below = max(tip.y + 24, box.isEmpty ? 0 : box.maxY + 6)
                y = below + size.height <= viewport.height - 4 ? below : min(tip.y - 24, box.isEmpty ? viewport.height : box.minY - 6) - size.height
            }
        }
        if !box.isEmpty, size.width > 64, x > box.maxX || x + size.width < box.minX {
            y = box.midY - size.height / 2
        }
        return CGSize(width: max(4, min(x, viewport.width - size.width - 4)), height: max(4, min(y, viewport.height - size.height - 4)))
    }
}

struct CanvasPointer<Badge: View>: View {
    @Environment(\.theme) private var theme
    let target: CGRect
    let viewport: CGSize
    var pointing = false
    var clicks = 0
    var pressed = false
    var verified = false
    var color: Color?
    var showArrow = true
    @ContentBuilder var badge: Badge
    @State private var released = 0

    var body: some View {
        let contact = clicks > 0 && released != clicks
        let rest = pointing || (clicks > 0 && (!contact || theme.motion.reduced))
        let place = PointerPlacement(target: target, viewport: viewport, pointing: rest)
        let tint = color ?? theme.colors.accent
        let edge = AppTheme.dark.colors.onAccent
        let down = contact || pressed
        ZStack(alignment: .topLeading) {
            if !place.box.isEmpty {
                FocusCorners().stroke(edge, lineWidth: 3.5)
                    .overlay { FocusCorners().stroke(verified && !contact ? theme.colors.ready : tint, lineWidth: 2) }
                    .frame(width: place.box.width, height: place.box.height)
                    .offset(x: place.box.minX, y: place.box.minY)
            }
            if CGRect(origin: .zero, size: viewport).contains(place.tip) {
                Circle().stroke(tint, lineWidth: 2)
                    .frame(width: 26, height: 26)
                    .scaleEffect(contact || theme.motion.reduced ? 1 : 1.24)
                    .opacity(contact ? 1 : 0)
                    .animation(contact ? nil : theme.motion.fade, value: contact)
                    .offset(x: target.midX - 13, y: target.midY - 13)
                if showArrow {
                    ArrowShape().fill(down && color == nil ? theme.colors.accentStrong : tint)
                        .overlay { ArrowShape().stroke(edge, style: StrokeStyle(lineWidth: 1.25, lineJoin: .round)) }
                        .frame(width: 16, height: 21)
                        .scaleEffect(down && !theme.motion.reduced ? 0.95 : 1, anchor: .topLeading)
                        .scaleEffect(x: place.left ? -1 : 1, y: place.up ? -1 : 1, anchor: .topLeading)
                        .shadow(color: theme.colors.shadow.opacity(0.28), radius: 1, x: 0.75, y: 1.5)
                        .offset(x: place.tip.x, y: place.tip.y)
                        .animation(contact ? nil : theme.motion.snappy, value: down)
                }
                badge.visualEffect { content, proxy in content.offset(place.badge(proxy.size)) }
            }
        }
        .frame(width: viewport.width, height: viewport.height, alignment: .topLeading)
        .accessibilityHidden(true).allowsHitTesting(false)
        .task(id: clicks) {
            guard clicks > 0 else { return }
            try? await Task.sleep(for: .milliseconds(100))
            if !Task.isCancelled { released = clicks }
        }
    }
}
