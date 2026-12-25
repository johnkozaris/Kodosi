import SwiftUI

struct CanvasFileTitle: View {
    @Environment(\.theme) private var theme
    let name: String
    let available: Bool

    var body: some View {
        HStack(spacing: 6) {
            Image("KodosiMark", bundle: .module).renderingMode(.original).resizable().interpolation(.high).scaledToFit()
                .frame(width: 16, height: 16)
                .frame(width: 19, height: 19).raised(Radius.xs, fill: theme.colors.raised).accessibilityHidden(true)
            Text(verbatim: name).appTextStyle(.monoCaption).lineLimit(1).truncationMode(.middle)
            if available {
                Image(icon: .open).font(scaled: 10).accessibilityHidden(true)
            }
        }
        .controlHeight(26).touchTarget(Rectangle())
    }
}
