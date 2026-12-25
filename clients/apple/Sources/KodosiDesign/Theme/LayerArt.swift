import QuartzCore
import SwiftUI
#if os(macOS)
    import AppKit
#else
    import UIKit
#endif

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

private struct LayerHost<Setup: Hashable> {
    let setup: Setup
    let draw: @MainActor (Setup, LayerCanvas) -> Void

    @MainActor
    func update(_ view: LayerHostView, _ environment: EnvironmentValues) {
        view.update(setup) { layer, size, scale in
            draw(setup, LayerCanvas(layer: layer, size: size, scale: scale, environment: environment))
        }
    }
}

#if os(macOS)
    private typealias LayerPlatformView = NSView

    extension LayerHost: NSViewRepresentable {
        func makeNSView(context _: Context) -> LayerHostView { LayerHostView() }

        func updateNSView(_ view: LayerHostView, context: Context) {
            update(view, context.environment)
        }
    }
#else
    private typealias LayerPlatformView = UIView

    extension LayerHost: UIViewRepresentable {
        func makeUIView(context _: Context) -> LayerHostView { LayerHostView() }

        func updateUIView(_ view: LayerHostView, context: Context) {
            update(view, context.environment)
        }
    }
#endif

private final class LayerHostView: LayerPlatformView {
    private let content = CALayer()
    private var setup: AnyHashable?
    private var drawing: ((CALayer, CGSize, CGFloat) -> Void)?
    private var drawn: CGSize?

    override init(frame: CGRect) {
        super.init(frame: frame)
        #if os(macOS)
            wantsLayer = true
            layer?.addSublayer(content)
        #else
            isUserInteractionEnabled = false
            layer.addSublayer(content)
            registerForTraitChanges([UITraitDisplayScale.self]) { (view: LayerHostView, _: UITraitCollection) in
                view.redraw()
            }
        #endif
    }

    @available(*, unavailable)
    required init?(coder _: NSCoder) {
        fatalError("init(coder:) is not available")
    }

    func update(_ setup: AnyHashable, draw: @escaping (CALayer, CGSize, CGFloat) -> Void) {
        drawing = draw
        guard setup != self.setup else { return }
        self.setup = setup
        redraw()
    }

    #if os(macOS)
        override var isFlipped: Bool { true }
        override func hitTest(_: NSPoint) -> NSView? { nil }

        override func layout() {
            super.layout()
            if drawn != bounds.size { redraw() }
        }

        override func viewDidMoveToWindow() {
            super.viewDidMoveToWindow()
            redraw()
        }

        override func viewDidChangeBackingProperties() {
            super.viewDidChangeBackingProperties()
            redraw()
        }
    #else
        override func layoutSubviews() {
            super.layoutSubviews()
            if drawn != bounds.size { redraw() }
        }

        override func didMoveToWindow() {
            super.didMoveToWindow()
            redraw()
        }
    #endif

    private func redraw() {
        guard window != nil else {
            content.sublayers = nil
            drawn = nil
            return
        }
        guard let drawing, bounds.width > 0, bounds.height > 0 else { return }
        drawn = bounds.size
        CATransaction.begin()
        CATransaction.setDisableActions(true)
        content.frame = bounds
        content.sublayers = nil
        content.removeAllAnimations()
        content.masksToBounds = false
        content.cornerRadius = 0
        #if os(macOS)
            drawing(content, bounds.size, window?.backingScaleFactor ?? 1)
        #else
            drawing(content, bounds.size, traitCollection.displayScale)
        #endif
        CATransaction.commit()
    }
}
