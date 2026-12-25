import SwiftUI

public extension View {
    /// Keeps the chosen row of a list that scrolls in sight, with the margins of the list around it.
    func keepsInSight(_ chosen: (some Hashable & Sendable)?) -> some View {
        modifier(KeepsInSight(chosen: chosen))
    }
}

private struct KeepsInSight<Row: Hashable & Sendable>: ViewModifier {
    let chosen: Row?
    @State private var position = ScrollPosition(idType: Row.self)

    func body(content: Content) -> some View {
        content.scrollPosition($position).onChange(of: chosen) { _, chosen in
            if let chosen { position.scrollTo(id: chosen) }
        }
    }
}
