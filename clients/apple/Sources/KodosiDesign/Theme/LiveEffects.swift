import QuartzCore
import SwiftUI

private struct Shimmer: ViewModifier {
    @Environment(\.theme) private var theme
    @Environment(\.onScreen) private var onScreen
    let active: Bool

    func body(content: Content) -> some View {
        if active, onScreen, theme.motion.loops {
            content.overlay {
                LayerArt(setup: Sheen(light: theme.colors.ink), draw: Sheen.draw)
                    .mask(content)
            }
        } else {
            content
        }
    }
}

struct Sheen: Hashable {
    static let period: TimeInterval = 1.9

    let light: Color

    @MainActor
    static func draw(_ sheen: Sheen, _ canvas: LayerCanvas) {
        let light = canvas.color(sheen.light)
        let clear = light.copy(alpha: 0) ?? light
        let band = CAGradientLayer()
        band.colors = [clear, light, clear]
        band.startPoint = CGPoint(x: 0, y: 0.5)
        band.endPoint = CGPoint(x: 1, y: 0.5)
        let width = max(canvas.size.width * 0.5, 40)
        canvas.place(band, CGRect(x: -width, y: 0, width: width, height: canvas.size.height))
        let pass = CABasicAnimation(keyPath: "position.x")
        pass.fromValue = -width / 2
        pass.toValue = canvas.size.width + width / 2
        pass.timingFunction = CAMediaTimingFunction(controlPoints: 1 / 3, 0, 2 / 3, 1)
        band.add(pass.looping(period: period), forKey: "sheen")
    }
}

private struct Wash<Value: Equatable>: ViewModifier {
    @Environment(\.theme) private var theme
    let trigger: Value
    let radius: CGFloat
    @State private var washed: Date?

    func body(content: Content) -> some View {
        content
            .background {
                if let washed, !theme.motion.reduced {
                    LayerArt(setup: Glow(at: washed, color: theme.colors.glowAmber, radius: radius), draw: Glow.draw)
                }
            }
            .onChange(of: trigger) { washed = .now }
    }
}

struct Glow: Hashable {
    static let rise: TimeInterval = 0.18
    static let fall: TimeInterval = 2.4

    let at: Date
    let color: Color
    let radius: CGFloat

    @MainActor
    static func draw(_ glow: Glow, _ canvas: LayerCanvas) {
        let elapsed = Date.now.timeIntervalSince(glow.at)
        guard elapsed < rise + fall else { return }
        let face = CALayer()
        face.backgroundColor = canvas.color(glow.color)
        face.opacity = 0
        canvas.place(face, CGRect(origin: .zero, size: canvas.size), radius: glow.radius)
        let flash = CAKeyframeAnimation(keyPath: "opacity")
        flash.values = [0, 0.3, 0]
        flash.keyTimes = [0, NSNumber(value: rise / (rise + fall)), 1]
        flash.timingFunctions = [CAMediaTimingFunction(name: .easeOut), CAMediaTimingFunction(name: .easeOut)]
        flash.duration = rise + fall
        flash.beginTime = face.convertTime(CACurrentMediaTime(), from: nil) - elapsed
        face.add(flash, forKey: "wash")
    }
}

private struct Bounce<Value: Equatable>: ViewModifier {
    @Environment(\.theme) private var theme
    let value: Value

    func body(content: Content) -> some View {
        if theme.motion.reduced {
            content
        } else {
            content.symbolEffect(.bounce, value: value)
        }
    }
}

private struct Hop: ViewModifier {
    @Environment(\.theme) private var theme
    let on: Bool
    @State private var hops = 0

    func body(content: Content) -> some View {
        content
            .keyframeAnimator(initialValue: 0.0, trigger: hops) { view, lift in
                view.offset(y: -lift)
            } keyframes: { _ in
                SpringKeyframe(4, duration: 0.16, spring: .snappy)
                SpringKeyframe(0, duration: 0.34, spring: .bouncy)
            }
            .onChange(of: on) { _, now in
                if now, !theme.motion.reduced {
                    hops += 1
                }
            }
    }
}

private struct Arrive: ViewModifier {
    @Environment(\.theme) private var theme
    @State private var shown = false
    let delay: Double
    let rise: CGFloat

    func body(content: Content) -> some View {
        content
            .opacity(shown ? 1 : 0)
            .offset(y: shown ? 0 : rise)
            .onAppear {
                guard !shown else { return }
                guard !theme.motion.reduced else { shown = true; return }
                withAnimation(theme.motion.soft?.delay(delay)) { shown = true }
            }
    }
}

public extension View {
    func shimmer(_ active: Bool = true) -> some View {
        modifier(Shimmer(active: active))
    }

    func wash(trigger: some Equatable, radius: CGFloat = Radius.lg) -> some View {
        modifier(Wash(trigger: trigger, radius: radius))
    }

    func arrive(delay: Double = 0, rise: CGFloat = 8) -> some View {
        modifier(Arrive(delay: delay, rise: rise))
    }

    func bounce(on value: some Equatable) -> some View {
        modifier(Bounce(value: value))
    }

    func hop(when on: Bool) -> some View {
        modifier(Hop(on: on))
    }
}

public extension AnyTransition {
    static var rise: AnyTransition {
        .asymmetric(
            insertion: .opacity.combined(with: .offset(y: 8)).combined(with: .scale(scale: 0.97, anchor: .bottom)),
            removal: .opacity,
        )
    }

    static var pop: AnyTransition {
        .scale(scale: 0.9).combined(with: .opacity)
    }
}
