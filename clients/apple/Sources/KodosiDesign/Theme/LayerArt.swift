import QuartzCore
import SwiftUI

struct LayerArt<Setup: Hashable>: View {
    let setup: Setup
    let draw: @MainActor (Setup, LayerCanvas) -> Void

    var body: some View {
        LayerHost(setup: setup, draw: draw)
            .allowsHitTesting(false)
            .accessibilityHidden(true)
    }
}

@MainActor
struct LayerCanvas {
    let layer: CALayer
    let size: CGSize
    let scale: CGFloat
    let environment: EnvironmentValues

    func color(_ color: Color) -> CGColor {
        color.resolve(in: environment).cgColor
    }

    func place(_ sublayer: CALayer, _ frame: CGRect, radius: CGFloat = 0) {
        sublayer.frame = frame
        sublayer.cornerRadius = radius
        sublayer.cornerCurve = .continuous
        sublayer.contentsScale = scale
        layer.addSublayer(sublayer)
    }

    /// A band of light from top to bottom. It stands out of sight on the left.
    func band(of color: Color, width: CGFloat) -> CALayer {
        let light = self.color(color)
        let clear = light.copy(alpha: 0) ?? light
        let band = CAGradientLayer()
        band.colors = [clear, light, clear]
        band.startPoint = CGPoint(x: 0, y: 0.5)
        band.endPoint = CGPoint(x: 1, y: 0.5)
        place(band, CGRect(x: -width, y: 0, width: width, height: size.height))
        return band
    }

    /// Lets a band glide through to the right, again and again.
    func glide(_ band: CALayer, period: TimeInterval, timing: CAMediaTimingFunction = CAMediaTimingFunction(name: .easeInEaseOut)) {
        let pass = CABasicAnimation(keyPath: "position.x")
        pass.fromValue = -band.bounds.width / 2
        pass.toValue = size.width + band.bounds.width / 2
        pass.timingFunction = timing
        band.add(pass.looping(period: period), forKey: "glide")
    }
}

func loopPhase(_ period: TimeInterval) -> TimeInterval {
    Date.now.timeIntervalSinceReferenceDate.truncatingRemainder(dividingBy: period)
}

extension CAAnimation {
    func looping(period: TimeInterval) -> Self {
        duration = period
        repeatCount = .infinity
        isRemovedOnCompletion = false
        timeOffset = loopPhase(period)
        preferredFrameRateRange = .loop
        return self
    }
}

extension CAFrameRateRange {
    static let loop = CAFrameRateRange(minimum: 15, maximum: 30, preferred: 30)
}

private struct LayerHost<Setup: Hashable>: LayerRepresentable {
    let setup: Setup
    let draw: @MainActor (Setup, LayerCanvas) -> Void

    func update(_ view: LayerHostView, _ environment: EnvironmentValues) {
        view.update(setup) { layer, size, scale in
            draw(setup, LayerCanvas(layer: layer, size: size, scale: scale, environment: environment))
        }
    }
}

private final class LayerHostView: LayerView {
    private let content = CALayer()
    private var setup: AnyHashable?
    private var drawing: ((CALayer, CGSize, CGFloat) -> Void)?
    private var drawn: LayerView.Surface?

    required init(frame: CGRect) {
        super.init(frame: frame)
        host?.addSublayer(content)
    }

    func update(_ setup: AnyHashable, draw: @escaping (CALayer, CGSize, CGFloat) -> Void) {
        drawing = draw
        guard setup != self.setup else { return }
        self.setup = setup
        redraw()
    }

    override func surfaceChanged() {
        if surface != drawn { redraw() }
    }

    private func redraw() {
        let surface = surface
        drawn = surface
        guard surface.live else {
            content.sublayers = nil
            return
        }
        guard let drawing, surface.size.width > 0, surface.size.height > 0 else { return }
        CATransaction.begin()
        CATransaction.setDisableActions(true)
        content.frame = bounds
        content.sublayers = nil
        content.removeAllAnimations()
        content.masksToBounds = false
        content.cornerRadius = 0
        drawing(content, surface.size, surface.scale)
        CATransaction.commit()
    }
}
