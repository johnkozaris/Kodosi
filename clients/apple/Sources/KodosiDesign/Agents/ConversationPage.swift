import SwiftUI
#if os(iOS)
    import UIKit
#endif

/// Some rows of a conversation that come and go together. What a person says begins a part, and a long turn has many.
struct ConversationPart<Row: Identifiable<String>>: Identifiable {
    private static var mostRows: Int { 12 }

    let id: String
    let rows: ArraySlice<Row>

    /// The space that it takes until it was made once.
    var estimate: CGFloat { CGFloat(rows.count) * 80 }

    static func parts(_ rows: [Row], begins: (Row) -> Bool) -> [Self] {
        var starts: [Int] = []
        for (index, row) in rows.enumerated() where begins(row) || index - (starts.last ?? -mostRows) == mostRows {
            starts.append(index)
        }
        return zip(starts, starts.dropFirst() + [rows.count]).map { Self(id: rows[$0].id, rows: rows[$0 ..< $1]) }
    }
}

/// The parts of a conversation, one below the other. A part more than a page away from what is in sight is only the space
/// that it takes.
///
/// A lazy stack guesses that space from what it has made. After a long answer it takes a short message for a long one, the
/// end of the page lies below the last row, and nothing is in sight there. Here a part keeps the height that it had, and the
/// newest ones always exist, so the end is exact. Only a part that was never near has an estimate. When it gets its height
/// above what is in sight, the page moves by the difference.
struct ConversationPage<Row: Identifiable<String>, Content: View>: View {
    @Environment(\.pagePlace) private var place
    let parts: [ConversationPart<Row>]
    let following: Bool
    @Binding var position: ScrollPosition
    @ContentBuilder let content: (ConversationPart<Row>) -> Content
    @State private var opened = RowStates()
    @State private var page = PageParts()

    var body: some View {
        let newest = newest
        VStack(alignment: .leading, spacing: 0) {
            ForEach(parts.enumerated(), id: \.element.id) { index, part in
                PartOrSpace(state: page[part.id], stays: index >= newest, estimate: part.estimate) {
                    content(part)
                } told: { told($0, of: part) }
                    .id(part.id)
            }
        }
        .environment(\.rowStates, opened)
        .onGeometryChange(for: CGRect.self) { $0.bounds(of: .scrollView(axis: .vertical)) ?? .zero } action: { sees($0) }
        .onChange(of: parts.last?.id) { sees(page.sight) }
        #if os(iOS)
            .background { PageMark(place: place).allowsHitTesting(false) }
        #endif
    }

    /// The first of the parts that always exist. They fill the page when each row is only a step. Its height is known before
    /// the first rows come. Without it they fill the highest window.
    private var newest: Int {
        let enough = page.sight.height > 0 ? Int((page.sight.height / 26).rounded(.up)) : 60
        var first = parts.count, rows = 0
        while first > 0, rows < enough {
            first -= 1
            rows += parts[first].rows.count
        }
        return first
    }

    /// Decides for all parts at once, with heights and a place of the page that belong together. A part that looked for itself
    /// would do it while another one has its new height and the page has not moved yet, and come or go for nothing.
    private func sees(_ sight: CGRect) {
        page.sight = sight
        let around = sight.insetBy(dx: 0, dy: -sight.height)
        var top: CGFloat = 0
        for part in parts {
            let state = page[part.id], height = state.height ?? part.estimate
            let near = top < around.maxY && top + height > around.minY
            if near != state.exists { state.exists = near }
            top += height
        }
    }

    /// A part has its height. What a person reads stays where it is when that was only a space above it until now. The parts
    /// below stand somewhere else then, and for somebody who does not scroll nothing else says so.
    private func told(_ height: CGFloat, of part: ConversationPart<Row>) {
        let state = page[part.id], before = state.height ?? part.estimate, wasSpace = state.isSpace
        (state.height, state.isSpace) = (height, false)
        guard height != before else { return }
        let top = parts.prefix { $0.id != part.id }.reduce(0) { $0 + (page[$1.id].height ?? $1.estimate) }
        if wasSpace, top < page.sight.minY { move(by: height - before) }
        if !following { sees(page.sight) }
    }

    /// The one way that the page moves by a distance. SwiftUI holds the end by itself, but not while a person scrolls.
    private func move(by points: CGFloat) {
        guard let place, !following || position.isPositionedByUser else { return }
        page.sight.origin.y += points
        #if os(iOS)
            place.move(by: points)
        #else
            place.top += points
            position.scrollTo(y: place.top)
        #endif
    }
}

/// Where a page stands. What is on it moves it from there.
@MainActor
final class PagePlace {
    #if os(iOS)
        fileprivate weak var mark: UIView?

        /// SwiftUI can only send a page to a place. That ends its roll, and a finger on the page pulls it back to where it was.
        /// A new offset of the scroll view itself leaves both alone: they go on from there.
        fileprivate func move(by points: CGFloat) {
            var view = mark?.superview
            while let around = view, !(around is UIScrollView) { view = around.superview }
            (view as? UIScrollView)?.contentOffset.y += points
        }
    #else
        var top: CGFloat = 0
    #endif
}

extension EnvironmentValues {
    @Entry var pagePlace: PagePlace?
}

#if os(iOS)
    /// Stands behind a page, so that the scroll view around it can be found.
    private struct PageMark: UIViewRepresentable {
        let place: PagePlace?

        func makeUIView(context _: Context) -> UIView {
            let mark = UIView()
            place?.mark = mark
            return mark
        }

        func updateUIView(_: UIView, context _: Context) {}
    }
#endif

/// The parts of a page by their names, and what of it is in sight.
@MainActor
private final class PageParts {
    var sight = CGRect.zero
    private var states: [String: PartState] = [:]

    subscript(id: String) -> PartState {
        if let state = states[id] { return state }
        let state = PartState()
        states[id] = state
        return state
    }
}

@MainActor
@Observable
private final class PartState {
    /// Not more than a page away from what is in sight.
    var exists = false
    /// The height that it had when it existed last.
    @ObservationIgnored var height: CGFloat?
    /// Until it has told its height.
    @ObservationIgnored var isSpace = true
}

private struct PartOrSpace<Content: View>: View {
    let state: PartState
    let stays: Bool
    let estimate: CGFloat
    @ContentBuilder let content: () -> Content
    let told: (CGFloat) -> Void

    var body: some View {
        if stays || state.exists {
            content().onGeometryChange(for: CGFloat.self) { $0.size.height } action: { told($0) }
        } else {
            Color.clear.frame(height: state.height ?? estimate).onAppear { state.isSpace = true }
        }
    }
}
