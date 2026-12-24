import KodosiBridge
import KodosiDesign
import SwiftUI

struct FriendsSection: View {
    @Environment(PeopleStore.self) private var people
    @Environment(\.theme) private var theme

    var body: some View {
        ListGroup {
            NavigationLink(value: PeopleRoute()) {
                ListRow(String(localized: "Friends"), subtitle: people.facts.isEmpty ? nil : people.facts,
                        symbol: .friends, tint: TileTint.blue)
                {
                    HStack(spacing: 10) {
                        if !people.incoming.isEmpty {
                            CountBadge(count: people.incoming.count).transition(AnyTransition.pop)
                        }
                        Disclosure()
                    }
                }
            }
            .buttonStyle(ListRowButtonStyle())
            .accessibilityIdentifier("settings.friends")
        }
        .animation(theme.motion.snappy, value: people.incoming.count)
    }
}
