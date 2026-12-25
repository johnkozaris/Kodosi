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
    let light: Color
    let still: Bool

    @MainActor
    static func draw(_ art: GlidingLight, _ canvas: LayerCanvas) {
        let band = canvas.band(of: art.light, width: max(canvas.size.height * 8, canvas.size.width * 0.45))
        if art.still {
            band.position.x = canvas.size.width / 2
        } else {
            canvas.glide(band, period: 2.4)
        }
    }
}
