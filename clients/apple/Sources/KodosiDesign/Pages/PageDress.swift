import SwiftUI

/// How a page of Kodosi's own looks now: its colors, and how large its letters are.
@MainActor
struct PageDress: DynamicProperty {
    @Environment(\.theme) private var theme
    @Environment(\.self) private var environment
    #if os(iOS)
        @ScaledMetric(relativeTo: .body) private var textSize: CGFloat = 100
    #endif

    var look: [String: String] {
        theme.look(in: environment)
    }

    var scale: Double {
        #if os(iOS)
            Double(textSize) / 100
        #else
            Double(theme.textScale)
        #endif
    }
}
