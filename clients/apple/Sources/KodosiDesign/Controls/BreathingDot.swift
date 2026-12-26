import QuartzCore
import SwiftUI

/// A dot that moves when it comes. It can stay for hours, so it stands still after that.
public struct BreathingDot: View {
    @Environment(\.theme) private var theme
    public let color: Color
    public var size: CGFloat = 7

    public init(color: Color, size: CGFloat = 7) {
        self.color = color
        self.size = size
    }

    public var body: some View {
        Circle().fill(color).frame(width: size, height: size)
            .overlay {
                if theme.motion.loops {
                    LayerArt(setup: Breath(color: color, size: size), draw: Breath.draw)
                        .frame(width: size * 2.6, height: size * 2.6)
                }
            }
            .accessibilityHidden(true)
    }
}

struct Breath: Hashable {
    let color: Color
    let size: CGFloat

    @MainActor
    static func draw(_ breath: Breath, _ canvas: LayerCanvas) {
        let ring = CAShapeLayer()
        let bounds = CGRect(x: 0, y: 0, width: breath.size, height: breath.size)
        ring.path = CGPath(ellipseIn: bounds, transform: nil)
        ring.fillColor = nil
        ring.strokeColor = canvas.color(breath.color)
        ring.lineWidth = 1.5
        ring.opacity = 0
        canvas.place(ring, bounds.offsetBy(dx: (canvas.size.width - breath.size) / 2, dy: (canvas.size.height - breath.size) / 2))
        let grow = CABasicAnimation(keyPath: "transform.scale")
        grow.fromValue = 1
        grow.toValue = 2.4
        let fade = CABasicAnimation(keyPath: "opacity")
        fade.fromValue = 0.55
        fade.toValue = 0
        let group = CAAnimationGroup()
        group.animations = [grow, fade]
        group.timingFunction = CAMediaTimingFunction(name: .easeOut)
        group.duration = 1.6
        group.repeatCount = 3
        ring.add(group, forKey: "breath")
    }
}
