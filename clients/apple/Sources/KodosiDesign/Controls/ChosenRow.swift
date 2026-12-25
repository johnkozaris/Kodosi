import SwiftUI

public extension View {
    /// Keeps the chosen row of a list that scrolls in sight, and with the first one also what stands above it.
    func keepsInSight<Row: Hashable & Sendable>(_ chosen: Row?, first: Row?) -> some View {
        modifier(KeepsInSight(chosen: chosen, first: first))
    }
}

private struct KeepsInSight<Row: Hashable & Sendable>: ViewModifier {
    let chosen: Row?
    let first: Row?
    @State private var position = ScrollPosition(idType: Row.self)

    func body(content: Content) -> some View {
        content.scrollPosition($position).onChange(of: chosen) { _, chosen in
            guard let chosen else { return }
            if chosen == first {
                position.scrollTo(edge: .top)
            } else {
                position.scrollTo(id: chosen)
            }
        }
    }
}
