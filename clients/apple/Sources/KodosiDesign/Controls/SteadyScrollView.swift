import SwiftUI
#if os(macOS)
    import AppKit
#endif

/// Cap the proposal, not the frame: short panels should return their unused space.
struct HeightLimit: Layout {
    let limit: CGFloat
    let minimum: CGFloat

    init(_ limit: CGFloat, minimum: CGFloat = 0) {
        self.limit = limit
        self.minimum = minimum
    }

    func sizeThatFits(proposal: ProposedViewSize, subviews: Subviews, cache _: inout ()) -> CGSize {
        guard let content = subviews.first else { return .zero }
        let ideal = content.sizeThatFits(ProposedViewSize(width: proposal.width, height: nil))
        let height = available(proposal)
        guard ideal.height > height else { return ideal }
        return content.sizeThatFits(ProposedViewSize(width: proposal.width, height: height))
    }

    func placeSubviews(in bounds: CGRect, proposal: ProposedViewSize, subviews: Subviews, cache _: inout ()) {
        let height = min(bounds.height, available(proposal))
        subviews.first?.place(at: bounds.origin, proposal: ProposedViewSize(width: proposal.width, height: height))
    }

    private func available(_ proposal: ProposedViewSize) -> CGFloat {
        max(minimum, min(proposal.height ?? limit, limit))
    }
}

/// A scroll view that its own bar cannot unsettle.
///
/// A Mac with a mouse has bars that take room beside the content. Such a bar must not change what decides whether it is
/// there: words that wrap again get another height, and that can send the bar away and call it back without an end.
public struct SteadyScrollView<Content: View>: View {
    private enum Size {
        case free
        case page(VerticalAlignment)
        case upTo(width: CGFloat?, height: CGFloat)
    }

    private let axes: Axis.Set
    private let size: Size
    private let content: Content
    #if os(macOS)
        @Environment(\.isEnabled) private var isEnabled
        /// Where the content is bigger than the view may get.
        @State private var over: Axis.Set = []
    #endif

    public init(_ axes: Axis.Set = .vertical, @ContentBuilder content: () -> Content) {
        self.axes = axes
        size = .free
        self.content = content()
    }

    /// A page of words in the space that it gets. The place of the bar stays free while there is none, and content that is
    /// shorter than the page stands at its top, its center or its bottom.
    public init(page alignment: VerticalAlignment, @ContentBuilder content: () -> Content) {
        axes = .vertical
        size = .page(alignment)
        self.content = content()
    }

    /// As high as its content, up to a height.
    public init(upTo height: CGFloat, @ContentBuilder content: () -> Content) {
        axes = .vertical
        size = .upTo(width: nil, height: height)
        self.content = content()
    }

    /// As wide and as high as its content, up to a size.
    init(upTo room: CGSize, @ContentBuilder content: () -> Content) {
        axes = [.horizontal, .vertical]
        size = .upTo(width: room.width, height: room.height)
        self.content = content()
    }

    public var body: some View {
        switch size {
        case .free:
            scroll(content)
        case let .page(alignment):
            GeometryReader { room in
                let page = content.environment(\.pageHeight, room.size.height)
                #if os(macOS)
                    // A scroll view aligns with an inset. That comes one step after the content, and calls the bar as well.
                    // A stack in the height of the page would give each part the same share, and cut the words of a longer one.
                    scroll(
                        VStack(spacing: 0) { page }
                            .fixedSize(horizontal: false, vertical: true)
                            .frame(width: max(0, room.size.width - ScrollBarRoom.shared.width))
                            .frame(minHeight: room.size.height.rounded(.down), alignment: Alignment(horizontal: .center, vertical: alignment)),
                    )
                #else
                    scroll(page)
                        .defaultScrollAnchor(alignment == .bottom ? .bottom : alignment == .center ? .center : nil, for: .alignment)
                #endif
            }
        case let .upTo(width, height):
            Group {
                #if os(macOS)
                    scroll(
                        content.onGeometryChange(for: Axis.Set.self) { content in
                            var over: Axis.Set = content.size.height > height ? .vertical : []
                            if let width, content.size.width > width { over.insert(.horizontal) }
                            return over
                        } action: { over = $0 },
                    )
                    .transformEnvironment(\.horizontalScrollIndicatorVisibility) { hides(.horizontal, &$0) }
                    .transformEnvironment(\.verticalScrollIndicatorVisibility) { hides(.vertical, &$0) }
                #else
                    scroll(content)
                #endif
            }
            .frame(maxWidth: width, maxHeight: height).fixedSize(horizontal: width != nil, vertical: true)
        }
    }

    private func scroll(_ content: some View) -> some View {
        #if os(macOS)
            ScrollView(axes) { content.environment(\.isEnabled, isEnabled) }
                .environment(\.isEnabled, true)
        #else
            ScrollView(axes) { content }
        #endif
    }

    #if os(macOS)
        /// A view that follows its content is a fraction of a point smaller at times, and some steps behind while the content
        /// grows. Neither is a reason for a bar.
        private func hides(_ axis: Axis.Set, _ visibility: inout ScrollIndicatorVisibility) {
            if ScrollBarRoom.shared.width > 0, !over.contains(axis) { visibility = .never }
        }
    #endif
}

extension View {
    /// Shows the bar of a scroll view for a moment once it holds more than it shows. SwiftUI's own flash on appearing comes
    /// before the view is on the screen, and nobody sees it.
    func hintsAtMore() -> some View {
        modifier(MoreHint())
    }
}

private struct MoreHint: ViewModifier {
    @State private var more = false

    func body(content: Content) -> some View {
        content
            .onScrollGeometryChange(for: Bool.self) { $0.contentSize.height > $0.containerSize.height + 1 } action: { _, now in
                Task { more = now }
            }
            .scrollIndicatorsFlash(trigger: more)
    }
}

#if os(macOS)
    /// Stands behind what a scroll view holds, and says whether the scroll view cuts it at its edge. SwiftUI's own setting
    /// takes a change over one step late.
    struct ScrollEdge: LayerRepresentable {
        let cuts: Bool

        func update(_ view: Edge, _: EnvironmentValues) {
            view.cuts = cuts
        }

        final class Edge: LayerView {
            var cuts = true {
                didSet { surfaceChanged() }
            }

            override func surfaceChanged() {
                guard let scroll = enclosingScrollView, scroll.clipsToBounds != cuts else { return }
                scroll.clipsToBounds = cuts
                scroll.contentView.clipsToBounds = cuts
            }
        }
    }

    /// The width that a scroll bar takes from the content. None where bars come only while a person scrolls: they lie over it.
    @MainActor @Observable
    private final class ScrollBarRoom {
        static let shared = ScrollBarRoom()
        private(set) var width = ScrollBarRoom.width

        private static var width: CGFloat {
            NSScroller.preferredScrollerStyle == .legacy ? NSScroller.scrollerWidth(for: .regular, scrollerStyle: .legacy) : 0
        }

        private init() {
            NotificationCenter.default.addObserver(
                forName: NSScroller.preferredScrollerStyleDidChangeNotification, object: nil, queue: .main,
            ) { [weak self] _ in
                MainActor.assumeIsolated { self?.width = Self.width }
            }
        }
    }
#endif
