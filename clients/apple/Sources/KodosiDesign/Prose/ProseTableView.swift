import KodosiBridge
import SwiftUI

struct ProseTableView: View {
    @Environment(\.theme) private var theme
    let table: ProseTable
    @State private var room: CGFloat = 0

    var body: some View {
        let rows = [table.header] + table.rows
        let frame = RoundedRectangle(cornerRadius: Radius.md, style: .continuous)
        SteadyScrollView(.horizontal) {
            ProseTableLayout(columns: table.sides.count, room: room) {
                Rectangle().fill(theme.colors.band)
                ForEach(rows.indices.dropFirst(), id: \.self) { _ in
                    Rectangle().fill(theme.colors.hairline.opacity(theme.isDark ? 0.5 : 0.7))
                }
                ForEach(rows.indices, id: \.self) { row in
                    ForEach(table.sides.indices, id: \.self) { column in
                        cell(rows[row][column], side: table.sides[column], title: row == 0)
                    }
                }
            }
            .background(theme.colors.surface)
            .clipShape(frame)
            .overlay { frame.strokeBorder(theme.colors.hairline, lineWidth: 0.5) }
        }
        .scrollBounceBehavior(.basedOnSize, axes: .horizontal)
        .onGeometryChange(for: CGFloat.self) { $0.size.width } action: { room = $0 }
    }

    private func cell(_ runs: [ProseRun], side: ProseTable.Side, title: Bool) -> some View {
        let alignment: Alignment = switch side {
        case .start: .leading
        case .center: .center
        case .end: .trailing
        }
        return ChatFindText(words: runs.marked(code: theme.colors.ink.opacity(0.08)))
            .font(mac: 13, ios: .subheadline, weight: title ? .semibold : .regular).lineSpacing(2)
            .foregroundStyle(theme.colors.ink).messageTextSelection().tint(theme.colors.accentStrong)
            .multilineTextAlignment(side == .end ? .trailing : side == .center ? .center : .leading)
            .frame(maxWidth: .infinity, alignment: alignment)
            .padding(.horizontal, 10).padding(.vertical, 6)
    }
}

private struct ProseTableLayout: Layout {
    private static let widest: CGFloat = 420
    private static let narrowest: CGFloat = 96
    private static let scrolled: CGFloat = 240

    let columns: Int
    let room: CGFloat

    private struct Frames {
        var widths: [CGFloat] = []
        var heights: [CGFloat] = []
    }

    func sizeThatFits(proposal _: ProposedViewSize, subviews: Subviews, cache _: inout ()) -> CGSize {
        let frames = frames(subviews)
        return CGSize(width: frames.widths.reduce(0, +), height: frames.heights.reduce(0, +))
    }

    func placeSubviews(in bounds: CGRect, proposal _: ProposedViewSize, subviews: Subviews, cache _: inout ()) {
        let frames = frames(subviews)
        let cells = cells(subviews)
        let width = frames.widths.reduce(0, +)
        var marks = subviews.prefix(subviews.count - cells.count)
        var y = bounds.minY
        for (row, height) in frames.heights.enumerated() {
            marks.popFirst()?.place(
                at: CGPoint(x: bounds.minX, y: y), proposal: ProposedViewSize(width: width, height: row == 0 ? height : 0.5),
            )
            var x = bounds.minX
            for column in 0 ..< columns {
                cells[cells.startIndex + row * columns + column].place(
                    at: CGPoint(x: x, y: y), proposal: ProposedViewSize(width: frames.widths[column], height: height),
                )
                x += frames.widths[column]
            }
            y += height
        }
    }

    private func cells(_ subviews: Subviews) -> Subviews.SubSequence {
        subviews.suffix(subviews.count / (columns + 1) * columns)
    }

    private func frames(_ subviews: Subviews) -> Frames {
        let cells = cells(subviews)
        guard columns > 0, !cells.isEmpty else { return Frames() }
        let rows = cells.count / columns
        func cell(_ row: Int, _ column: Int) -> LayoutSubview {
            cells[cells.startIndex + row * columns + column]
        }
        let ideal = (0 ..< columns).map { column in
            min(Self.widest, (0 ..< rows).map { cell($0, column).sizeThatFits(.unspecified).width }.max() ?? 0)
        }
        let widths = Self.widths(ideal, room: room)
        let heights = (0 ..< rows).map { row in
            (0 ..< columns).map { column in
                cell(row, column).sizeThatFits(ProposedViewSize(width: widths[column], height: nil)).height
            }
            .max() ?? 0
        }
        return Frames(widths: widths, heights: heights)
    }

    private static func widths(_ ideal: [CGFloat], room: CGFloat) -> [CGFloat] {
        guard room > 0, ideal.reduce(0, +) > room else { return ideal }
        var widths = ideal
        var left = room
        var waiting = ideal.count
        for column in ideal.indices.sorted(by: { ideal[$0] < ideal[$1] }) {
            widths[column] = min(ideal[column], (left / CGFloat(waiting)).rounded(.down))
            left -= widths[column]
            waiting -= 1
        }
        let reads = zip(widths, ideal).allSatisfy { $0 >= min($1, narrowest) }
        return reads ? widths : ideal.map { min($0, scrolled) }
    }
}
