import KodosiDesign
import SwiftUI

/// The key for what a person can do with a session or with Dosi.
struct ActionsKey: View {
    @Environment(\.theme) private var theme

    var body: some View {
        Image(icon: .menu)
            .font(.system(size: 11.5, weight: .semibold))
            .foregroundStyle(theme.colors.accentStrong)
            .frame(width: 26, height: 26)
            .contentShape(Rectangle())
    }
}
