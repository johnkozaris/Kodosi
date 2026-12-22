import SwiftUI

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

public struct SteadyScrollView<Content: View>: View {
    @Environment(\.isEnabled) private var isEnabled
    private let axes: Axis.Set
    private let content: Content

    public init(_ axes: Axis.Set = .vertical, @ContentBuilder content: () -> Content) {
        self.axes = axes
        self.content = content()
    }

    public var body: some View {
        #if os(macOS)
            ScrollView(axes) { content.environment(\.isEnabled, isEnabled) }
                .environment(\.isEnabled, true)
        #else
            ScrollView(axes) { content }
        #endif
    }
}
