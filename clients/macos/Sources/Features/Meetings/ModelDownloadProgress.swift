import KodosiDesign
import SwiftUI

/// How far the models are that write the words on this Mac.
struct ModelDownloadProgress: View {
    @Environment(\.theme) private var theme
    let share: Double
    let label: Text

    var body: some View {
        HStack(spacing: 7) {
            if share > 0 {
                ProgressRing(value: share, size: 14, lineWidth: 2)
            } else {
                Spinner(size: 14)
            }
            label.fixedSize(horizontal: false, vertical: true)
            Text(share, format: .percent.precision(.fractionLength(0))).monospacedDigit().fixedSize()
        }
        .appTextStyle(.footnote).foregroundStyle(theme.colors.inkMuted)
        .accessibilityElement(children: .combine)
    }
}
