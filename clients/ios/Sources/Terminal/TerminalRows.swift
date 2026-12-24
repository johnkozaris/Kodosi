import KodosiTerminal
import SwiftUI

nonisolated enum TerminalRows {
    static let minimum = 10

    static func height(room: CGFloat, rows: Int, metrics: TerminalRowMetrics?, scale: CGFloat) -> CGFloat {
        guard let metrics, metrics.cellHeightPixels > 0, scale > 0 else { return room }
        let pixels = CGFloat(rows) * CGFloat(metrics.cellHeightPixels) + CGFloat(metrics.insetPixels)
        return max(room, pixels / scale)
    }

    static func top(room: CGFloat, height: CGFloat, cursor: ClosedRange<CGFloat>?, textEnd: UInt16?) -> CGFloat {
        let hidden = max(0, height - room)
        guard let cursor else { return hidden }
        let bottom = textEnd.map { (CGFloat($0) + 1) * (cursor.upperBound - cursor.lowerBound) }
        if bottom == nil, cursor.lowerBound >= hidden { return hidden }
        return min(hidden, max(0, (bottom ?? cursor.upperBound) - room))
    }

    /// Terminal text joins wrapped lines and drops trailing blank rows. Query physical rows instead.
    @concurrent static func textEnd(above first: UInt16, in renderer: TerminalRendererSession) async -> UInt16? {
        func occupied(from row: UInt16) -> Bool {
            guard let text = renderer.readViewportText(fromRow: row) else { return true }
            return text.utf8.contains { $0 != 32 && $0 != 10 && $0 != 13 && $0 != 9 }
        }
        guard !occupied(from: first) else { return nil }
        var low: UInt16 = 0
        var high = first
        while low < high, !Task.isCancelled {
            let middle = low + (high - low) / 2
            if occupied(from: middle) { low = middle + 1 } else { high = middle }
        }
        return low == 0 ? nil : low
    }
}

struct TerminalRowsFrame<Content: View>: View {
    @ObservedObject private var renderer: TerminalRendererSession
    @Environment(\.displayScale) private var scale
    @State private var textEnd: UInt16?
    private let rows: UInt16?
    private let content: (CGFloat) -> Content

    init(renderer: TerminalRendererSession, rows: UInt16?, @ContentBuilder content: @escaping (CGFloat) -> Content) {
        _renderer = ObservedObject(wrappedValue: renderer)
        self.rows = rows
        self.content = content
    }

    var body: some View {
        GeometryReader { proxy in
            let room = proxy.size.height
            // Another device can own a taller grid. Show it without asking the host to resize to it.
            let requested = TerminalRows.height(room: room, rows: TerminalRows.minimum, metrics: renderer.rowMetrics, scale: scale)
            let height = TerminalRows.height(room: requested, rows: Int(rows ?? 0), metrics: renderer.rowMetrics, scale: scale)
            let cursor = height > room ? renderer.cursor.row : nil
            // Some full-screen programs park a hidden cursor below the last thing they drew.
            let check = cursor.flatMap { row -> UInt16? in
                let cell = row.upperBound - row.lowerBound
                guard cell > 0, height - room >= cell, height - row.upperBound < 2 * cell else { return nil }
                return UInt16(clamping: Int((height - room) / cell))
            }
            content(requested)
                .frame(width: proxy.size.width, height: height)
                .offset(y: -TerminalRows.top(room: room, height: height, cursor: cursor, textEnd: check == nil ? nil : textEnd))
                .frame(width: proxy.size.width, height: room, alignment: .top)
                .task(id: check) {
                    guard let check else { return }
                    for await _ in Observations({ renderer.cursor.screenRevision }) {
                        let end = await TerminalRows.textEnd(above: check, in: renderer)
                        guard !Task.isCancelled else { return }
                        if textEnd != end { textEnd = end }
                        try? await Task.sleep(for: .milliseconds(80))
                    }
                }
        }
        .clipped()
    }
}
