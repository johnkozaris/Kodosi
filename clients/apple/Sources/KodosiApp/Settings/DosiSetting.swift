import KodosiBridge
import KodosiDesign
import SwiftUI

public struct DosiSetting: View {
    private let dosi: DosiStore

    public init(_ dosi: DosiStore) {
        self.dosi = dosi
    }

    public var body: some View {
        ListGroup(footer: "Dosi is your personal assistant with full access to one of your computers. It runs there with the agent you choose and uses that agent’s plan.") {
            SwitchRow(String(localized: "Use Dosi"), symbol: .dosi, tint: TileTint.orange,
                      isOn: Binding(get: { dosi.status.on }, set: dosi.use))
                .accessibilityIdentifier("settings.dosi.on")
        }
    }
}
