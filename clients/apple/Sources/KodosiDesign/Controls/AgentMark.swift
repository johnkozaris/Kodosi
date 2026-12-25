import KodosiBridge
import SwiftUI

public struct AgentMark: View {
    public enum Activity: Equatable, Sendable { case asleep, awake, working, progress(Int) }

    @Environment(\.theme) private var theme
    public let kind: AgentKind
    public var account: Int?
    public var size: CGFloat = 22
    public var activity: Activity = .awake
    public var root = false

    public init(kind: AgentKind, account: Int? = nil, size: CGFloat = 22, activity: Activity = .awake, root: Bool = false) {
        self.kind = kind
        self.account = account
        self.size = size
        self.activity = activity
        self.root = root
    }

    private var shape: RoundedRectangle {
        RoundedRectangle(cornerRadius: size * 0.3, style: .continuous)
    }

    private var asleep: Bool {
        activity == .asleep
    }

    private var tint: Color {
        kind.tint(account: account)
    }

    public var body: some View {
        ZStack {
            shape.fill(asleep
                ? LinearGradient.fromTopLeft([theme.colors.raised.mix(with: tint, by: 0.14), theme.colors.raised.mix(with: tint, by: 0.3)])
                : .lit(tint))
            shape.strokeBorder(LinearGradient.rim(asleep ? 0.12 : 0.4), lineWidth: max(0.5, size * 0.03))
            light
            glyph.foregroundStyle(asleep ? tint.mix(with: theme.colors.ink, by: 0.35) : .white)
        }
        .frame(width: size, height: size)
        .shadow(color: theme.colors.shadow.opacity(asleep ? 0 : (theme.isDark ? 0.45 : 0.2)), radius: size * 0.1, x: size * 0.03, y: size * 0.07)
        .animation(theme.motion.fade, value: activity)
        .accessibilityElement(children: .ignore)
        .accessibilityHidden(true)
    }

    @ContentBuilder
    private var light: some View {
        let width = max(1.5, size * 0.07)
        switch activity {
        case .working:
            LightRim(onTile: .working, cornerRadius: size * 0.3, lineWidth: width).transition(.opacity)
        case let .progress(percent):
            LightRim(onTile: .progress(Double(percent) / 100), cornerRadius: size * 0.3, lineWidth: width).transition(.opacity)
        case .asleep, .awake:
            EmptyView()
        }
    }

    @ContentBuilder
    private var glyph: some View {
        if let asset = kind.asset {
            Image(asset, bundle: .module).renderingMode(.template).resizable().scaledToFit().frame(width: size * 0.6, height: size * 0.6)
        } else {
            if root {
                HStack(spacing: size * 0.05) {
                    Image(icon: .hash).font(.system(size: size * 0.4))
                        .foregroundStyle(asleep ? AppTheme.dark.colors.caution.opacity(0.7) : AppTheme.dark.colors.caution)
                    RoundedRectangle(cornerRadius: size * 0.03).frame(width: size * 0.15, height: size * 0.36)
                }
            } else {
                Image(icon: .prompt).font(.system(size: size * 0.52))
            }
        }
    }
}

public struct HelperMarks: View {
    @Environment(\.theme) private var theme
    public let kind: AgentKind
    public var account: Int?
    public let count: Int

    public init(kind: AgentKind, account: Int? = nil, count: Int) {
        self.kind = kind
        self.account = account
        self.count = count
    }

    public var body: some View {
        HStack(spacing: 2) {
            ForEach(0 ..< min(count, 3), id: \.self) { _ in
                RoundedRectangle(cornerRadius: 2, style: .continuous).fill(kind.tint(account: account))
                    .frame(width: 6, height: 6)
                    .transition(AnyTransition.pop)
            }
        }
        .animation(theme.motion.snappy, value: min(count, 3))
        .accessibilityElement()
        .accessibilityLabel(Text("\(count) helpers work", bundle: .module))
        .tip(Text("\(count) helpers work", bundle: .module))
    }
}
