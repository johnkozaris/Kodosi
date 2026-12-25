import QuartzCore
import SwiftUI

public struct CursorBlock: View {
    public enum Blink: Hashable, Sendable {
        case steady, fading, typing
    }

    @Environment(\.theme) private var theme
    public var width: CGFloat = 9
    public var height: CGFloat = 17
    public var blink: Blink = .fading

    public init(width: CGFloat = 9, height: CGFloat = 17, blinks: Bool = true) {
        self.init(width: width, height: height, blink: blinks ? .fading : .steady)
    }

    public init(width: CGFloat, height: CGFloat, blink: Blink) {
        self.width = width
        self.height = height
        self.blink = blink
    }

    public var body: some View {
        let radius = max(1, width * 0.14)
        Group {
            if blink == .steady || !theme.motion.loops {
                RoundedRectangle(cornerRadius: radius, style: .continuous).fill(theme.colors.accent)
            } else {
                LayerArt(setup: Cursor(color: theme.colors.accent, radius: radius, blink: blink), draw: Cursor.draw)
            }
        }
        .frame(width: width, height: height)
        .accessibilityHidden(true)
    }
}

struct Cursor: Hashable {
    let color: Color
    let radius: CGFloat
    let blink: CursorBlock.Blink

    @MainActor
    static func draw(_ cursor: Cursor, _ canvas: LayerCanvas) {
        let block = CALayer()
        block.backgroundColor = canvas.color(cursor.color)
        canvas.place(block, CGRect(origin: .zero, size: canvas.size), radius: cursor.radius)
        switch cursor.blink {
        case .steady:
            break
        case .fading:
            let fade = CABasicAnimation(keyPath: "opacity")
            fade.fromValue = 1
            fade.toValue = 0.25
            fade.autoreverses = true
            fade.timingFunction = CAMediaTimingFunction(name: .easeInEaseOut)
            let loop = fade.looping(period: 0.62)
            loop.timeOffset = loopPhase(1.24)
            block.add(loop, forKey: "blink")
        case .typing:
            let blink = CAKeyframeAnimation(keyPath: "opacity")
            blink.values = [1, 0, 0, 1, 1].map { Float($0) }
            blink.keyTimes = [0, 0.08, 0.44, 0.52, 1]
            blink.beginTime = block.convertTime(CACurrentMediaTime(), from: nil) + 1.1
            blink.duration = 1
            blink.repeatCount = .infinity
            blink.isRemovedOnCompletion = false
            blink.preferredFrameRateRange = .loop
            block.add(blink, forKey: "blink")
        }
    }
}
