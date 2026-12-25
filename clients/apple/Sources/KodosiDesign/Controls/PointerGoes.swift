import SwiftUI

public extension View {
    /// Runs when the pointer goes to this view. One that comes under a pointer that rests is not meant.
    func onPointing(_ action: @escaping () -> Void) -> some View {
        modifier(PointerGoes(action: action))
    }
}

private struct PointerGoes: ViewModifier {
    let action: () -> Void
    @State private var last: CGPoint?

    func body(content: Content) -> some View {
        content.onContinuousHover(coordinateSpace: .global) { phase in
            guard case let .active(point) = phase else {
                last = nil
                return
            }
            let moved = last.map { $0 != point } ?? false
            last = point
            if moved { action() }
        }
    }
}
