import SwiftUI

/// Some rows of a conversation that come and go together. What a person says begins a part, and a long turn has many.
struct ConversationPart<Row: Identifiable<String>>: Identifiable {
    private static var mostRows: Int { 30 }

    let id: String
    let rows: ArraySlice<Row>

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
    /// More than the highest window shows.
    private static var newestRows: Int { 60 }

    @Environment(\.pagePlace) private var place
    let parts: [ConversationPart<Row>]
    let following: Bool
    @Binding var position: ScrollPosition
    @ContentBuilder let content: (ConversationPart<Row>) -> Content
    @State private var opened = RowStates()

    var body: some View {
        let newest = newest
        VStack(alignment: .leading, spacing: 0) {
            ForEach(parts.enumerated(), id: \.element.id) { index, part in
                PartOrSpace(stays: index >= newest, estimate: CGFloat(part.rows.count) * 80, move: move) { content(part) }
                    .id(part.id)
            }
        }
        .environment(\.rowStates, opened)
    }

    /// The first of the parts that always exist.
    private var newest: Int {
        var first = parts.count, rows = 0
        while first > 0, rows < Self.newestRows {
            first -= 1
            rows += parts[first].rows.count
        }
        return first
    }

    /// The one way that the page moves by a distance. SwiftUI holds the end by itself, but not while a person scrolls.
    private func move(by points: CGFloat) {
        guard let place, !following || position.isPositionedByUser else { return }
        place.top += points
        position.scrollTo(y: place.top)
    }
}

/// Where a page stands. What is on it moves it from there.
@MainActor
final class PagePlace {
    var top: CGFloat = 0
}

extension EnvironmentValues {
    @Entry var pagePlace: PagePlace?
}

/// The height of a part and whether it begins above what is in sight.
private struct PartPlace: Equatable {
    let height: CGFloat
    let above: Bool
}

private final class PartHeight {
    var known: CGFloat?
    /// The space that stood here, until the part has its height again.
    var space: CGFloat?
}

private struct PartOrSpace<Content: View>: View {
    let stays: Bool
    let estimate: CGFloat
    let move: (CGFloat) -> Void
    @ContentBuilder let content: () -> Content
    /// Not more than a page away.
    @State private var near = false
    @State private var height = PartHeight()

    var body: some View {
        ZStack(alignment: .top) {
            if stays || near {
                content().onGeometryChange(for: PartPlace.self) { part in
                    PartPlace(height: part.size.height, above: (part.bounds(of: .scrollView(axis: .vertical))?.minY ?? 0) > 0)
                } action: { [height] now in
                    if let space = height.space, now.above, space != now.height { move(now.height - space) }
                    (height.known, height.space) = (now.height, nil)
                }
            } else {
                Color.clear.frame(height: height.known ?? estimate)
            }
        }
        .onGeometryChange(for: Bool.self) { part in
            guard let page = part.bounds(of: .scrollView(axis: .vertical)) else { return true }
            return page.insetBy(dx: 0, dy: -page.height).intersects(CGRect(origin: .zero, size: part.size))
        } action: { now in
            if now, !near, !stays { height.space = height.known ?? estimate }
            near = now
        }
    }
}
