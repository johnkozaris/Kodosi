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
///
/// A lazy list guesses the heights of the parts that it has not made, and guesses again after each step. So a place in points
/// does not hold there. A place inside a part does.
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

/// Goes to the part with the found line, which a lazy list may not have made yet. From where the list stands it does not
/// always get there. From its top it does.
private struct FoundPartFinder<Part: Hashable & Sendable>: ViewModifier {
    let part: Part?
    let token: String?
    @Binding var reached: String?
    @Binding var position: ScrollPosition

    func body(content: Content) -> some View {
        content.task(id: token) {
            guard let part, let token else {
                reached = nil
                return
            }
            for fromTop in [false, true] where reached != token {
                if fromTop {
                    position.scrollTo(edge: .top)
                    guard await (try? Task.sleep(for: .milliseconds(30))) != nil else { return }
                }
                position.scrollTo(id: part, anchor: .top)
                guard await (try? Task.sleep(for: .milliseconds(80))) != nil else { return }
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

    /// On the part of a lazy list with this ID. `token` names the search while the found line is in there.
    func keepsFoundLine(
        in part: some Hashable & Sendable, token: String?, reached: Binding<String?>, position: Binding<ScrollPosition>,
    ) -> some View {
        modifier(FoundLineKeeper(part: part, token: token, reached: reached, position: position))
    }

    /// On the list itself.
    func goesToFoundPart(
        _ part: (some Hashable & Sendable)?, token: String?, reached: Binding<String?>, position: Binding<ScrollPosition>,
    ) -> some View {
        modifier(FoundPartFinder(part: part, token: token, reached: reached, position: position))
    }
}
