import KodosiBridge
import SwiftUI

public struct DayDivider: View {
    #if os(iOS)
        private static let height: CGFloat = 22
        private static let top: CGFloat = 16
    #else
        private static let height: CGFloat = 20
        private static let top: CGFloat = 14
    #endif

    @Environment(\.theme) private var theme
    let date: Date

    public init(date: Date) {
        self.date = date
    }

    public var body: some View {
        Text(ProjectDates.day(date))
            .appTextStyle(.caption)
            .foregroundStyle(theme.colors.inkFaint)
            .padding(.horizontal, 10)
            .frame(minHeight: Self.height)
            .background(theme.colors.ink.opacity(0.06), in: Capsule())
            .frame(maxWidth: .infinity)
            .padding(.top, Self.top)
            .padding(.bottom, 4)
            .accessibilityAddTraits(.isHeader)
    }
}

public struct MessageTime: View {
    @Environment(\.theme) private var theme
    let date: Date
    let pending: Bool

    public init(date: Date, pending: Bool = false) {
        self.date = date
        self.pending = pending
    }

    public var body: some View {
        Group {
            if pending {
                Image(icon: .clock).accessibilityLabel(Text("waiting", bundle: .module))
            } else {
                Text(date, format: .dateTime.hour().minute())
            }
        }
        .appTextStyle(.caption2)
        .foregroundStyle(theme.colors.inkFaint)
    }
}

public struct BubbleShape: InsettableShape {
    private var inset: CGFloat = 0

    public init() {}

    public func inset(by amount: CGFloat) -> Self {
        var copy = self
        copy.inset += amount
        return copy
    }

    public func path(in rect: CGRect) -> Path {
        UnevenRoundedRectangle(
            topLeadingRadius: max(0, 14 - inset),
            bottomLeadingRadius: max(0, 14 - inset),
            bottomTrailingRadius: max(0, 4 - inset),
            topTrailingRadius: max(0, 14 - inset),
            style: .continuous,
        )
        .path(in: rect.insetBy(dx: inset, dy: inset))
    }
}

public extension View {
    func bubble(ofOthers: Bool = false) -> some View {
        modifier(Bubble(ofOthers: ofOthers))
    }
}

private struct Bubble: ViewModifier {
    @Environment(\.theme) private var theme
    let ofOthers: Bool

    func body(content: Content) -> some View {
        content
            .padding(.horizontal, 12)
            .padding(.vertical, 8)
            .background {
                RaisedBackground(shape: BubbleShape(), fill: ofOthers ? theme.colors.raised : theme.colors.lifted, elevation: .resting)
            }
    }
}
