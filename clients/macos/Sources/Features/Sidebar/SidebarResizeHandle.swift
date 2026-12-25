import SwiftUI

struct SidebarResizeHandle: View {
    @Environment(AppDependencies.self) private var deps
    @State private var start: CGFloat?
    let limit: CGFloat

    var body: some View {
        Color.clear
            .frame(width: 8)
            .contentShape(Rectangle())
            .pointerStyle(.columnResize)
            .gesture(
                DragGesture(minimumDistance: 1, coordinateSpace: .global)
                    .onChanged { drag in
                        let origin = start ?? min(limit, deps.workbench.sidebar.shownWidth)
                        start = origin
                        deps.workbench.sidebar.resize(to: min(limit, origin + drag.translation.width))
                    }
                    .onEnded { _ in start = nil },
            )
            .accessibilityHidden(true)
    }
}
