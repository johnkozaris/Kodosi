import SwiftUI

public struct DockItem: Identifiable, Sendable {
    public let id: Int
    public let title: String
    public let symbol: KodosiIcon
    public var count = 0
    public var progress: Double?
    public var fresh = false
    public var key: String?

    public init(
        id: Int, title: String, symbol: KodosiIcon, count: Int = 0, progress: Double? = nil, fresh: Bool = false, key: String? = nil,
    ) {
        self.id = id
        self.title = title
        self.symbol = symbol
        self.count = count
        self.progress = progress
        self.fresh = fresh
        self.key = key
    }
}

public struct SectionDock: View {
    #if os(iOS)
        private static let height: CGFloat = 34
        private static let padding: CGFloat = 14
    #else
        private static let height: CGFloat = 28
        private static let padding: CGFloat = 11
    #endif

    @Environment(\.theme) private var theme
    @Namespace private var thumb
    public let items: [DockItem]
    public let selection: Int
    public var identifier = "dock"
    /// Every section shows its name. Without it only the chosen one does, for a screen as narrow as a phone's.
    public var named = false
    public let select: (Int) -> Void

    public init(items: [DockItem], selection: Int, identifier: String = "dock", named: Bool = false, select: @escaping (Int) -> Void) {
        self.items = items
        self.selection = selection
        self.identifier = identifier
        self.named = named
        self.select = select
    }

    public var body: some View {
        HStack(spacing: 2) {
            ForEach(items) { item in
                let selected = item.id == selection
                Button {
                    select(item.id)
                } label: {
                    HStack(spacing: 6) {
                        glyph(item, selected: selected).hop(when: item.fresh)
                        if selected || named {
                            Text(item.title).fixedSize()
                                .transition(.opacity.combined(with: .offset(x: -6)))
                        }
                        if item.count > 0, named || !selected {
                            Text(item.count, format: .number).monospacedDigit()
                                .foregroundStyle(theme.colors.inkFaint)
                        }
                    }
                    .appTextStyle(.footnote)
                    .fontWeight(.medium)
                    .foregroundStyle(selected ? theme.colors.ink : theme.colors.inkMuted)
                    .padding(.horizontal, Self.padding)
                    .controlHeight(Self.height)
                    .background {
                        if selected {
                            RaisedBackground(shape: Capsule(), fill: theme.colors.raised, elevation: .resting)
                                .matchedGeometryEffect(id: "thumb", in: thumb)
                        }
                    }
                    .clipShape(Capsule())
                    .overlay(alignment: .topTrailing) {
                        if item.fresh, !selected {
                            BreathingDot(color: theme.colors.glowOrange, size: 6).offset(x: -3, y: 3)
                                .transition(AnyTransition.pop)
                        }
                    }
                    .touchTarget(Capsule())
                }
                .buttonStyle(.plain)
                .help(named ? "" : item.title)
                .accessibilityLabel(Text(item.title))
                .accessibilityValue(item.count > 0 ? Text(item.count, format: .number) : Text(verbatim: ""))
                .accessibilityAddTraits(selected ? .isSelected : [])
                .accessibilityIdentifier("\(identifier).\(item.key ?? String(item.id))")
            }
        }
        .padding(3)
        .wellCapsule()
        .animation(theme.motion.snappy, value: selection)
        .animation(theme.motion.snappy, value: items.map(\.count))
    }

    @ContentBuilder
    private func glyph(_ item: DockItem, selected: Bool) -> some View {
        if let progress = item.progress {
            ProgressRing(value: progress, size: 14, lineWidth: 2.4)
        } else {
            Image(icon: selected ? item.symbol.fill : item.symbol).font(scaled: 12, weight: .semibold)
                .foregroundStyle(selected ? theme.colors.accentStrong : theme.colors.inkMuted)
        }
    }
}
