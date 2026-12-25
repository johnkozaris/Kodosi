import KodosiDesign
import SwiftUI

/// The name of a page at its top, facts about it below, and keys at its other end.
struct PageHeader<Trailing: View>: View {
    @Environment(\.theme) private var theme
    let title: LocalizedStringKey
    var facts: String?

    @ContentBuilder let trailing: () -> Trailing

    var body: some View {
        HStack(alignment: .lastTextBaseline, spacing: 12) {
            VStack(alignment: .leading, spacing: 4) {
                Text(title).appTextStyle(.large).foregroundStyle(theme.colors.ink)
                if let facts {
                    Text(facts).appTextStyle(.footnote).foregroundStyle(theme.colors.inkMuted)
                }
            }
            Spacer(minLength: 12)
            trailing()
        }
    }
}
