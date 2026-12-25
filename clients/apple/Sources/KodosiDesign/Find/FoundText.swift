import SwiftUI

extension EnvironmentValues {
    /// The words that a person looks for, where the found line is.
    @Entry var findQuery: String?
}

struct FoundText: View {
    @Environment(\.findQuery) private var query
    @Environment(\.theme) private var theme
    let words: AttributedString

    private struct Match: TextAttribute {}

    var body: some View {
        if let query, let range = words.range(of: query, options: .caseInsensitive, locale: .current) {
            marked(range)
                .overlayPreferenceValue(Text.LayoutKey.self) { layouts in
                    if let text = layouts.first, let line = text.layout.first(where: { $0.contains { $0[Match.self] != nil } }) {
                        GeometryReader { proxy in
                            let middle = proxy[text.origin].y + line.typographicBounds.rect.midY
                            Color.clear.anchorPreference(key: FoundLine.self, value: .point(CGPoint(x: 0, y: middle))) { $0 }
                        }
                        .allowsHitTesting(false)
                    }
                }
        } else {
            Text(words)
        }
    }

    private func marked(_ range: Range<AttributedString.Index>) -> Text {
        let before = Text(AttributedString(words[..<range.lowerBound]))
        let after = Text(AttributedString(words[range.upperBound...]))
        var found = AttributedString(words[range])
        found.backgroundColor = theme.colors.accentSoft
        let match = Text(found).customAttribute(Match())
        let throughMatch = Text("\(before)\(match)")
        return Text("\(throughMatch)\(after)")
    }
}

struct FoundLine: PreferenceKey {
    static var defaultValue: Anchor<CGPoint>? { nil }

    static func reduce(value: inout Anchor<CGPoint>?, nextValue: () -> Anchor<CGPoint>?) {
        value = value ?? nextValue()
    }
}

/// Keeps the found line in the middle until the person scrolls. What is folded around it opens only after the first step.
/// Heights change above it, so its place is one inside its part.
private struct FoundLineKeeper<Part: Hashable & Sendable>: ViewModifier {
    private struct Goal: Equatable {
        let token: String
        let anchor: CGFloat
    }

    let part: Part
    let token: String?
    @Binding var reached: String?
    @Binding var position: ScrollPosition

    func body(content: Content) -> some View {
        content.overlayPreferenceValue(FoundLine.self) { point in
            if let point, let token {
                GeometryReader { proxy in
                    if let viewport = proxy.bounds(of: .scrollView(axis: .vertical)) {
                        let more = proxy.size.height - viewport.height
                        let anchor = abs(more) < 1 ? 0 : (proxy[point].y - viewport.height / 2) / more
                        Color.clear.onChange(of: Goal(token: token, anchor: anchor), initial: true) {
                            guard reached != token || !position.isPositionedByUser else { return }
                            reached = token
                            position.scrollTo(id: part, anchor: UnitPoint(x: 0.5, y: anchor))
                        }
                    }
                }
                .allowsHitTesting(false)
            }
        }
    }
}

private struct FoundOutline: View {
    @Environment(\.theme) private var theme

    var body: some View {
        RoundedRectangle(cornerRadius: Radius.sm)
            .strokeBorder(theme.colors.accent, lineWidth: 1)
            .anchorPreference(key: FoundLine.self, value: .center) { $0 }
            .allowsHitTesting(false)
    }
}

extension View {
    func foundOutline(_ selected: Bool) -> some View {
        overlay {
            if selected { FoundOutline() }
        }
    }

    /// On the part of a page with this ID. `token` names the search while the found line is in there.
    func keepsFoundLine(
        in part: some Hashable & Sendable, token: String?, reached: Binding<String?>, position: Binding<ScrollPosition>,
    ) -> some View {
        modifier(FoundLineKeeper(part: part, token: token, reached: reached, position: position))
    }

    /// On the page. A part far from what is in sight has its found line only once the page is there.
    func goesToFoundPart(
        _ part: (some Hashable & Sendable)?, token: String?, reached: Binding<String?>, position: Binding<ScrollPosition>,
    ) -> some View {
        onChange(of: token, initial: true) {
            if let part, token != nil {
                position.wrappedValue.scrollTo(id: part, anchor: .top)
            } else {
                reached.wrappedValue = nil
            }
        }
    }
}
