import KodosiDesign
import SwiftUI

struct NothingMatches: View {
    @Environment(\.theme) private var theme

    var body: some View {
        Text("Nothing matches.")
            .appTextStyle(.footnote)
            .foregroundStyle(theme.colors.inkMuted)
            .frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .top)
            .padding(.top, 40)
    }
}
