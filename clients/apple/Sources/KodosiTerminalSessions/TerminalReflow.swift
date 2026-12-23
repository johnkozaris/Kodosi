import Foundation
import Observation

/// The size that a terminal's lines have now. When a view asks for a very different one, the old lines would show in the
/// wrong places for a moment, so the view covers them until the new ones are there, or for a fifth of a second.
@MainActor
@Observable
public final class TerminalReflow {
    private struct Grid: Equatable {
        let columns: UInt16
        let rows: UInt16

        func differsWidely(from other: Self) -> Bool {
            abs(Int(columns) - Int(other.columns)) >= max(8, Int(other.columns) / 5) ||
                abs(Int(rows) - Int(other.rows)) >= max(5, Int(other.rows) / 3)
        }
    }

    private var shown: Grid?
    private var cover: Task<Void, Never>?
    @ObservationIgnored private var target: Grid?
    @ObservationIgnored private var latest = ContinuousClock.now

    public var rows: UInt16? { shown?.rows }
    public var waiting: Bool { cover != nil }

    func received(columns: UInt16, rows: UInt16) {
        let grid = Grid(columns: columns, rows: rows)
        shown = grid
        guard target == grid else { return }
        target = nil
        if waiting { coverUntil(min(latest, .now + .milliseconds(32))) }
    }

    func requested(columns: UInt16, rows: UInt16) {
        guard let shown else { return }
        let grid = Grid(columns: columns, rows: rows)
        let before = target
        guard grid != shown else {
            if before != nil { cancel() }
            return
        }
        guard waiting || grid.differsWidely(from: shown) else {
            target = nil
            return
        }
        target = grid
        if !waiting {
            if let before, !grid.differsWidely(from: before) { return }
            latest = .now + .milliseconds(220)
        }
        coverUntil(latest)
    }

    func cancel() {
        target = nil
        cover?.cancel()
        cover = nil
    }

    private func coverUntil(_ end: ContinuousClock.Instant) {
        cover?.cancel()
        cover = Task { [weak self] in
            try? await Task.sleep(until: end)
            if !Task.isCancelled { self?.cover = nil }
        }
    }
}
