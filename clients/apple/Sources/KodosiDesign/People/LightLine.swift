import QuartzCore
import SwiftUI

/// The way from one step of a sign-in to the next.
struct LightLine: View {
    enum Mode {
        case waiting, flowing, done
    }

    @Environment(\.theme) private var theme
    let mode: Mode

    var body: some View {
        Capsule()
            .fill(mode == .done ? theme.colors.accent : theme.colors.accentSoft)
            .overlay {
                if mode == .flowing {
                    LayerArt(setup: GlidingLight(light: theme.colors.accent, still: !theme.motion.loops), draw: GlidingLight.draw)
                        .clipShape(Capsule())
                }
            }
            .frame(height: 3)
            .animation(theme.motion.fade, value: mode)
    }
}

private struct GlidingLight: Hashable {
    static let period: TimeInterval = 2.4

    let light: Color
    let still: Bool

    @MainActor
    static func draw(_ art: GlidingLight, _ canvas: LayerCanvas) {
        let light = canvas.color(art.light)
        let band = CAGradientLayer()
        band.startPoint = CGPoint(x: 0, y: 0.5)
        band.endPoint = CGPoint(x: 1, y: 0.5)
        band.colors = [light.copy(alpha: 0), light, light.copy(alpha: 0)].compactMap(\.self)
        let width = max(canvas.size.height * 8, canvas.size.width * 0.45)
        canvas.place(band, CGRect(x: 0, y: 0, width: width, height: canvas.size.height))
        if art.still {
            band.position.x = canvas.size.width / 2
            return
        }
        let glide = CABasicAnimation(keyPath: "position.x")
        glide.fromValue = -width / 2
        glide.toValue = canvas.size.width + width / 2
        glide.timingFunction = CAMediaTimingFunction(name: .easeInEaseOut)
        band.add(glide.looping(period: period), forKey: "glide")
    }
}
