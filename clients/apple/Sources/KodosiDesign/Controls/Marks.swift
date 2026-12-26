import KodosiBridge
import SwiftUI

public struct IconTile: View {
    @Environment(\.theme) private var theme
    public let symbol: KodosiIcon
    public var tint: Color?
    public var size: CGFloat = 28

    public init(symbol: KodosiIcon, tint: Color? = nil, size: CGFloat = 28) {
        self.symbol = symbol
        self.tint = tint
        self.size = size
    }

    public var body: some View {
        let color = tint ?? theme.colors.accent
        let shape = RoundedRectangle(cornerRadius: size * 0.3, style: .continuous)
        Image(icon: symbol)
            .font(.system(size: size * 0.46, weight: .semibold))
            .foregroundStyle(.white)
            .frame(width: size, height: size)
            .background { shape.fill(LinearGradient.lit(color)) }
            .overlay { shape.strokeBorder(LinearGradient.rim(), lineWidth: 0.75) }
            .shadow(color: theme.colors.shadow.opacity(theme.isDark ? 0.4 : 0.18), radius: size * 0.08, x: 1, y: 2)
            .accessibilityHidden(true)
    }
}

public struct ProjectSigil: View {
    @Environment(\.theme) private var theme
    public let key: String
    public var size: CGFloat = 28

    public init(key: String, size: CGFloat = 28) {
        self.key = key
        self.size = size
    }

    public var body: some View {
        let tint = ProjectTint.color(for: key)
        let seed = StableHash.value(key)
        let shape = RoundedRectangle(cornerRadius: size * 0.3, style: .continuous)
        let gap = size * 0.07
        let inset = size * 0.2
        let cell = (size - inset * 2 - gap) / 2
        ZStack {
            shape.fill(LinearGradient.fromTopLeft([
                tint.mix(with: .white, by: 0.16), tint.mix(with: .black, by: 0.08), tint.mix(with: .black, by: 0.34),
            ]))
            VStack(spacing: gap) {
                ForEach(0 ..< 2, id: \.self) { row in
                    HStack(spacing: gap) {
                        ForEach(0 ..< 2, id: \.self) { column in
                            let lit = (seed >> UInt64(row * 2 + column + 3)) & 1 == 1 || row * 2 + column == Int(seed % 4)
                            RoundedRectangle(cornerRadius: cell * 0.28, style: .continuous)
                                .fill(.white.opacity(lit ? 0.92 : 0.28))
                                .frame(width: cell, height: cell)
                        }
                    }
                }
            }
            shape.strokeBorder(LinearGradient.rim(), lineWidth: max(0.5, size * 0.03))
        }
        .frame(width: size, height: size)
        .shadow(color: theme.colors.shadow.opacity(theme.isDark ? 0.45 : 0.2), radius: size * 0.1, x: size * 0.03, y: size * 0.07)
        .accessibilityHidden(true)
    }
}

public struct ShareBadge: View {
    @Environment(\.theme) private var theme
    public let project: String?
    public let ring: Color

    public init(project: String?, ring: Color) {
        self.project = project
        self.ring = ring
    }

    public var body: some View {
        RoundedRectangle(cornerRadius: 2.5, style: .continuous)
            .fill(project.map(ProjectTint.color(for:)) ?? theme.colors.inkFaint)
            .frame(width: 8, height: 8)
            .padding(2)
            .background(ring, in: RoundedRectangle(cornerRadius: 4, style: .continuous))
            .accessibilityHidden(true)
    }
}

public struct PlaceGlyph: View {
    public let kind: TerminalPlace.Kind

    public init(kind: TerminalPlace.Kind) {
        self.kind = kind
    }

    public static func symbol(for kind: TerminalPlace.Kind) -> KodosiIcon {
        switch kind {
        case .remote: .server
        case .container, .vm: .container
        }
    }

    public var body: some View {
        Image(icon: Self.symbol(for: kind))
    }
}

public extension KodosiIcon {
    static func computer(_ system: ComputerPower.System?) -> KodosiIcon {
        switch system {
        case .mac: .computerMac
        case .windows: .computerWindows
        case .linux: .computerLinux
        case nil: .machines
        }
    }
}

public struct KodosiWordmark: View {
    public var size: CGFloat = 17

    public init(size: CGFloat = 17) {
        self.size = size
    }

    public var body: some View {
        Image("KodosiWordmark", bundle: .module)
            .resizable().interpolation(.high).scaledToFit().frame(height: size * 1.2)
            .accessibilityElement(children: .ignore)
            .accessibilityLabel(Text(verbatim: "Kodosi"))
    }
}

public struct VerifiedSeal: View {
    @Environment(\.theme) private var theme
    let size: CGFloat

    public init(size: CGFloat = 13) {
        self.size = size
    }

    public var body: some View {
        Image(icon: .verified.fill)
            .font(scaled: size, weight: .semibold)
            .foregroundStyle(theme.colors.ready)
            .accessibilityLabel(Text("Verified", bundle: .module))
    }
}

public struct TogetherArt: View {
    @Environment(\.theme) private var theme
    let size: CGFloat
    let ring: Color?

    public init(size: CGFloat = 46, ring: Color? = nil) {
        self.size = size
        self.ring = ring
    }

    public var body: some View {
        let ring = ring ?? theme.colors.surface
        let center = size + 8
        HStack(spacing: -size * 0.22) {
            PersonAvatar(name: "A", key: "art.a", size: size, ring: ring)
            AgentMark(kind: .claude, size: center)
                .overlay { RoundedRectangle(cornerRadius: center * 0.3, style: .continuous).stroke(ring, lineWidth: 3).padding(-1.5) }
                .zIndex(1)
            AgentMark(kind: .shell, size: size)
                .overlay { RoundedRectangle(cornerRadius: size * 0.3, style: .continuous).stroke(ring, lineWidth: 3).padding(-1.5) }
            PersonAvatar(name: "B", key: "art.d", size: size, ring: ring)
        }
        .accessibilityElement(children: .ignore)
        .accessibilityHidden(true)
    }
}

/// Points down while what it stands for is open.
struct FoldChevron: View {
    @Environment(\.theme) private var theme
    let open: Bool

    var body: some View {
        Image(icon: .disclosure).font(mac: 8, ios: .caption2, weight: .bold)
            .rotationEffect(.degrees(open ? 90 : 0)).foregroundStyle(theme.colors.inkFaint)
            .accessibilityHidden(true)
    }
}

/// Stands beside words that say what is wrong.
public struct CautionDot: View {
    @Environment(\.theme) private var theme

    public init() {}

    public var body: some View {
        Circle().fill(theme.colors.caution).frame(width: 6, height: 6).accessibilityHidden(true)
    }
}

public struct ProgressRing: View {
    @Environment(\.theme) private var theme
    public let value: Double
    public var size: CGFloat = 16
    public var lineWidth: CGFloat = 2.5

    public init(value: Double, size: CGFloat = 16, lineWidth: CGFloat = 2.5) {
        self.value = value
        self.size = size
        self.lineWidth = lineWidth
    }

    public var body: some View {
        let done = value >= 1
        ZStack {
            Circle().stroke(theme.colors.ink.opacity(0.16), lineWidth: lineWidth)
            Circle().trim(from: 0, to: max(0, min(1, value)))
                .stroke(done ? theme.colors.ready : theme.colors.accent, style: StrokeStyle(lineWidth: lineWidth, lineCap: .round))
                .rotationEffect(.degrees(-90))
        }
        .frame(width: size, height: size)
        .animation(theme.motion.soft, value: value)
        .accessibilityHidden(true)
    }
}

public struct CountBadge: View {
    @Environment(\.theme) private var theme
    public let count: Int
    public var quiet = false

    public init(count: Int, quiet: Bool = false) {
        self.count = count
        self.quiet = quiet
    }

    public var body: some View {
        Text(verbatim: count > 99 ? "99+" : "\(count)")
            .font(scaled: 10, weight: .semibold, design: .rounded).monospacedDigit()
            .foregroundStyle(quiet ? theme.colors.inkMuted : theme.colors.onAccent)
            .padding(.horizontal, 5)
            .frame(minWidth: 17, minHeight: 17)
            .background(quiet ? theme.colors.ink.opacity(0.1) : theme.colors.accent, in: Capsule())
            .animation(theme.motion.snappy, value: count)
    }
}

/// Says that there is something new. It can stay for hours, so it stands still.
public struct NewDot: View {
    @Environment(\.theme) private var theme
    private let color: Color?
    private let size: CGFloat

    public init(color: Color? = nil, size: CGFloat = 8) {
        self.color = color
        self.size = size
    }

    public var body: some View {
        Circle().fill(color ?? theme.colors.accent).frame(width: size, height: size)
    }
}

public struct Tag: View {
    public enum Tone: Sendable { case neutral, accent, ready, caution, danger }

    @Environment(\.theme) private var theme
    public let text: String
    public var symbol: KodosiIcon?
    public var tone: Tone = .neutral

    public init(text: String, symbol: KodosiIcon? = nil, tone: Tone = .neutral) {
        self.text = text
        self.symbol = symbol
        self.tone = tone
    }

    public var body: some View {
        HStack(spacing: 4) {
            if let symbol {
                Image(icon: symbol).imageScale(.small).fontWeight(.bold)
            }
            Text(text).lineLimit(1)
        }
        .appTextStyle(.caption)
        .foregroundStyle(foreground)
        .padding(.horizontal, 8)
        .padding(.vertical, 3)
        .frame(minHeight: 20)
        .background(background, in: Capsule())
    }

    private var foreground: Color {
        switch tone {
        case .neutral: theme.colors.inkMuted
        case .accent: theme.colors.accentStrong
        case .ready: theme.colors.ready
        case .caution: theme.colors.caution
        case .danger: theme.colors.danger
        }
    }

    private var background: Color {
        switch tone {
        case .neutral: theme.colors.ink.opacity(0.08)
        case .accent: theme.colors.accentSoft
        case .ready: theme.colors.readySoft
        case .caution: theme.colors.cautionSoft
        case .danger: theme.colors.dangerSoft
        }
    }
}
