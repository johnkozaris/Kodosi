import QuartzCore
import SwiftUI

struct LightRim: View {
    enum Mode: Hashable, Sendable {
        case working
        case progress(Double)
    }

    static let tileLight = AppTheme.dark.colors.accentStrong
    static let tileCore = Color(red: 1, green: 0.96, blue: 0.92)
    static let tileGlow = tileLight.mix(with: tileCore, by: 0.5)

    @Environment(\.theme) private var theme
    let mode: Mode
    var cornerRadius: CGFloat?
    var lineWidth: CGFloat
    var onTile = false

    init(_ mode: Mode, cornerRadius: CGFloat? = nil, lineWidth: CGFloat = 2) {
        self.mode = mode
        self.cornerRadius = cornerRadius
        self.lineWidth = lineWidth
    }

    init(onTile mode: Mode, cornerRadius: CGFloat, lineWidth: CGFloat) {
        self.init(mode, cornerRadius: cornerRadius, lineWidth: lineWidth)
        onTile = true
    }

    var body: some View {
        let light = onTile ? Self.tileLight : theme.colors.accent
        let rim = RimShape(cornerRadius: cornerRadius).inset(by: lineWidth / 2)
        ZStack {
            switch mode {
            case .working where !theme.motion.loops:
                rim.stroke(onTile ? Self.tileGlow : light, lineWidth: lineWidth)
            case .working:
                if !onTile {
                    rim.stroke(light.opacity(0.2), lineWidth: lineWidth)
                }
                LayerArt(setup: TurningLight(cornerRadius: cornerRadius, lineWidth: lineWidth, light: light,
                                             core: onTile ? Self.tileCore : nil),
                         draw: TurningLight.draw)
            case let .progress(fraction):
                rim.stroke(light.opacity(0.22), lineWidth: lineWidth)
                rim.stroke(light, style: StrokeStyle(lineWidth: lineWidth, lineCap: .round)).mask(Wedge(fraction: fraction))
            }
        }
        .allowsHitTesting(false)
        .accessibilityHidden(true)
    }
}

struct RimShape: InsettableShape {
    var cornerRadius: CGFloat?
    var inset: CGFloat = 0

    func path(in rect: CGRect) -> Path {
        let rect = rect.insetBy(dx: inset, dy: inset)
        let radius = min(cornerRadius.map { $0 - inset } ?? .infinity, min(rect.width, rect.height) / 2)
        return Path(roundedRect: rect, cornerRadius: max(0, radius), style: .continuous)
    }

    func inset(by amount: CGFloat) -> RimShape {
        RimShape(cornerRadius: cornerRadius, inset: inset + amount)
    }
}

@Animatable
struct Wedge: Shape {
    var fraction: Double

    func path(in rect: CGRect) -> Path {
        let center = CGPoint(x: rect.midX, y: rect.midY)
        var path = Path()
        path.move(to: center)
        path.addArc(center: center, radius: hypot(rect.width, rect.height), startAngle: .degrees(-90),
                    endAngle: .degrees(-90 + 360 * min(max(fraction, 0), 1)), clockwise: false)
        path.closeSubpath()
        return path
    }
}

struct TurningLight: Hashable {
    static let period: TimeInterval = 4

    let cornerRadius: CGFloat?
    let lineWidth: CGFloat
    let light: Color
    let core: Color?

    @MainActor
    static func draw(_ art: TurningLight, _ canvas: LayerCanvas) {
        let bounds = CGRect(origin: .zero, size: canvas.size)
        let shape = RimShape(cornerRadius: art.cornerRadius)
        let side = hypot(bounds.width, bounds.height)
        if art.core != nil {
            let edge = (side - min(bounds.width, bounds.height)) / (2 * side)
            let reach = 0.42 * min(bounds.width, bounds.height) / side
            let wash = CAGradientLayer()
            wash.type = .radial
            wash.colors = [canvas.color(art.light.opacity(0.34)), canvas.color(art.light.opacity(0))]
            wash.startPoint = CGPoint(x: 0.5, y: edge)
            wash.endPoint = CGPoint(x: 0.5 + reach, y: edge + reach)
            art.turn(wash, within: shape.path(in: bounds), lineWidth: nil, on: canvas)
        }
        let arc = CAGradientLayer()
        arc.type = .conic
        arc.startPoint = CGPoint(x: 0.5, y: 0.5)
        arc.endPoint = CGPoint(x: 0.5, y: 0)
        let stops = (0 ... 36).map { Double($0) / 36 }
        arc.colors = stops.map { location in
            let glow = Self.glow(at: location)
            let color = art.core.map { art.light.mix(with: $0, by: Double(glow * glow * glow)) } ?? art.light
            return canvas.color(color.opacity(glow))
        }
        arc.locations = stops.map { NSNumber(value: $0) }
        art.turn(arc, within: shape.inset(by: art.lineWidth / 2).path(in: bounds), lineWidth: art.lineWidth, on: canvas)
    }

    static func glow(at location: Double) -> CGFloat {
        let ahead = location <= 0.5
        let degrees = (ahead ? location : 1 - location) * 360
        let spread: Double = ahead ? 20 : 36
        return CGFloat(exp(-(degrees * degrees) / (2 * spread * spread)))
    }

    @MainActor
    private func turn(_ gradient: CAGradientLayer, within path: Path, lineWidth: CGFloat?, on canvas: LayerCanvas) {
        let bounds = CGRect(origin: .zero, size: canvas.size)
        let mask = CAShapeLayer()
        mask.frame = bounds
        mask.contentsScale = canvas.scale
        mask.path = path.cgPath
        if let lineWidth {
            mask.fillColor = nil
            mask.strokeColor = CGColor(gray: 0, alpha: 1)
            mask.lineWidth = lineWidth
        } else {
            mask.fillColor = CGColor(gray: 0, alpha: 1)
        }
        let side = hypot(bounds.width, bounds.height)
        gradient.frame = CGRect(x: bounds.midX - side / 2, y: bounds.midY - side / 2, width: side, height: side)
        gradient.contentsScale = canvas.scale
        let holder = CALayer()
        holder.mask = mask
        holder.addSublayer(gradient)
        canvas.place(holder, bounds)
        let spin = CABasicAnimation(keyPath: "transform.rotation.z")
        spin.fromValue = 0
        spin.toValue = 2 * Double.pi
        spin.timingFunction = CAMediaTimingFunction(name: .linear)
        gradient.add(spin.looping(period: Self.period), forKey: "turn")
    }
}
