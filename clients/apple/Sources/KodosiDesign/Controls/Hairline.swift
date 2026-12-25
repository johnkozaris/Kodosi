import SwiftUI

/// The line between two rows: half a point thin, but never thinner than a pixel. Between two pixels it does not show, and on a
/// screen without Retina every other line of a list was missing.
public struct Hairline: View {
    @Environment(\.theme) private var theme
    @Environment(\.pixelLength) private var pixel
    private let strength: Double

    public init(_ strength: Double = 0.6) {
        self.strength = strength
    }

    public var body: some View {
        Rectangle().fill(theme.colors.hairline.opacity(strength)).frame(height: max(pixel, 0.5))
    }
}
