import SwiftUI

public struct SegmentOption<Value: Hashable>: Identifiable {
    public let value: Value
    public let title: String
    public var symbol: KodosiIcon?
    public var count: Int?

    public init(value: Value, title: String, symbol: KodosiIcon? = nil, count: Int? = nil) {
        self.value = value
        self.title = title
        self.symbol = symbol
        self.count = count
    }

    public var id: Value {
        value
    }
}

private enum Segment {
    #if os(iOS)
        static let height: CGFloat = 34
        static let compactHeight: CGFloat = 30
        static let padding: CGFloat = 14
        static let compactPadding: CGFloat = 12
    #else
        static let height: CGFloat = 28
        static let compactHeight: CGFloat = 24
        static let padding: CGFloat = 13
        static let compactPadding: CGFloat = 10
    #endif
}

private struct SelectedSegmentBounds: PreferenceKey {
    static var defaultValue: Anchor<CGRect>? {
        nil
    }

    static func reduce(value: inout Anchor<CGRect>?, nextValue: () -> Anchor<CGRect>?) {
        value = nextValue() ?? value
    }
}

public struct SegmentedPill<Value: Hashable>: View {
    @Environment(\.theme) private var theme
    #if os(iOS)
        @Environment(\.dynamicTypeSize) private var typeSize
    #endif
    @Binding public var selection: Value
    public let options: [SegmentOption<Value>]
    public var compact = false
    public var symbolic = false
    public var radius: CGFloat?
    public var segmentPadding: CGFloat?
    public var identifier = "segment"

    public init(selection: Binding<Value>, options: [SegmentOption<Value>], compact: Bool = false, symbolic: Bool = false,
                radius: CGFloat? = nil, segmentPadding: CGFloat? = nil, identifier: String = "segment")
    {
        _selection = selection
        self.options = options
        self.compact = compact
        self.symbolic = symbolic
        self.radius = radius
        self.segmentPadding = segmentPadding
        self.identifier = identifier
    }

    private var stacked: Bool {
        #if os(iOS)
            typeSize.isAccessibilitySize
        #else
            false
        #endif
    }

    /// Its ends are round where it has no corner.
    private var corner: CGFloat? {
        stacked ? Radius.xl : radius
    }

    private var innerCorner: CGFloat? {
        corner.map { max(0, $0 - 3) }
    }

    public var body: some View {
        let track = (stacked ? AnyLayout(VStackLayout(spacing: 2)) : AnyLayout(HStackLayout(spacing: 2))) {
            segments
        }
        .backgroundPreferenceValue(SelectedSegmentBounds.self) { anchor in
            GeometryReader { proxy in
                if let anchor {
                    let rect = proxy[anchor]
                    thumbFace.frame(width: rect.width, height: rect.height)
                        .position(x: rect.midX, y: rect.midY)
                        .animation(theme.motion.snappy, value: selection)
                }
            }
        }
        .padding(3)
        if let corner {
            track.well(corner)
        } else {
            track.wellCapsule()
        }
    }

    private var segments: some View {
        ForEach(options) { option in
            let selected = option.value == selection
            let horizontalPadding = segmentPadding ?? (compact ? Segment.compactPadding : Segment.padding)
            Button {
                selection = option.value
            } label: {
                HStack(spacing: 6) {
                    if let symbol = option.symbol {
                        if symbolic {
                            Image(icon: selected ? symbol.fill : symbol).font(.system(size: compact ? 11 : 12, weight: .semibold))
                        } else {
                            Image(icon: selected ? symbol.fill : symbol).font(scaled: compact ? 11 : 12, weight: .semibold)
                        }
                    }
                    if !symbolic {
                        Text(option.title)
                        #if os(iOS)
                            .lineLimit(stacked ? nil : 1)
                            .minimumScaleFactor(stacked ? 1 : 0.7)
                        #endif
                    }
                    if let count = option.count, count > 0 {
                        CountBadge(count: count, quiet: true)
                    }
                }
                .appTextStyle(compact ? .footnote : .subhead)
                .fontWeight(.medium)
                .foregroundStyle(selected ? theme.colors.ink : theme.colors.inkMuted)
                .padding(.horizontal, horizontalPadding)
                .controlHeight(compact ? Segment.compactHeight : Segment.height, holdsWords: !symbolic)
                .frame(maxWidth: stacked ? .infinity : nil)
                .anchorPreference(key: SelectedSegmentBounds.self, value: .bounds) { selected ? $0 : nil }
                .modifier(SegmentTarget(radius: innerCorner))
            }
            .buttonStyle(.plain)
            .transaction { $0.animation = nil }
            .modifier(SymbolTip(title: symbolic ? option.title : nil))
            .accessibilityAddTraits(selected ? .isSelected : [])
            .accessibilityIdentifier("\(identifier).\(String(describing: option.value))")
        }
    }

    private struct SegmentTarget: ViewModifier {
        let radius: CGFloat?

        func body(content: Content) -> some View {
            if let radius {
                content.touchTarget(RoundedRectangle(cornerRadius: radius, style: .continuous))
            } else {
                content.touchTarget(Capsule())
            }
        }
    }

    private struct SymbolTip: ViewModifier {
        let title: String?

        func body(content: Content) -> some View {
            if let title {
                content.tip(verbatim: title).accessibilityLabel(Text(verbatim: title))
            } else {
                content
            }
        }
    }

    @ContentBuilder
    private var thumbFace: some View {
        if let innerCorner {
            RaisedBackground(shape: RoundedRectangle(cornerRadius: innerCorner, style: .continuous), fill: theme.colors.raised, elevation: .resting)
        } else {
            RaisedBackground(shape: Capsule(), fill: theme.colors.raised, elevation: .resting)
        }
    }
}

public extension SegmentedPill {
    /// Becomes a menu where it does not fit.
    func fitting(_ title: String) -> some View {
        ViewThatFits(in: .horizontal) {
            fixedSize()
            MenuPicker(title: LocalizedStringKey(title), selection: $selection, values: options.map(\.value), label: { value in
                options.first { $0.value == value }?.title ?? ""
            }, identifier: identifier)
        }
    }
}

/// A setting with a few choices beside its name.
public struct ChoiceSetting<Value: Hashable>: View {
    let title: String
    let subtitle: String?
    let symbol: KodosiIcon?
    let tint: Color?
    @Binding var selection: Value
    let options: [SegmentOption<Value>]
    let identifier: String

    public init(_ title: String, subtitle: String? = nil, symbol: KodosiIcon? = nil, tint: Color? = nil, selection: Binding<Value>,
                options: [SegmentOption<Value>], identifier: String)
    {
        self.title = title
        self.subtitle = subtitle
        self.symbol = symbol
        self.tint = tint
        _selection = selection
        self.options = options
        self.identifier = identifier
    }

    public var body: some View {
        ListRow(title, subtitle: subtitle, symbol: symbol, tint: tint) {
            SegmentedPill(selection: $selection, options: options, compact: true, identifier: identifier).fitting(title)
        }
        .wholeSubtitle()
        .accessibilityElement(children: .contain)
        .accessibilityLabel(Text(verbatim: title))
        #if os(iOS)
            .sensoryFeedback(.selection, trigger: selection)
        #endif
    }
}
