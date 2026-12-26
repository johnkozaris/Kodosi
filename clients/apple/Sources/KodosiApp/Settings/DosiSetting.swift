import KodosiBridge
import KodosiDesign
import SwiftUI

public struct DosiSetting: View {
    private let dosi: DosiStore

    public init(_ dosi: DosiStore) {
        self.dosi = dosi
    }

    public var body: some View {
        ListGroup {
            SwitchRow(String(localized: "Use Dosi"),
                      subtitle: String(localized: "Your personal assistant. Ask it anything from any of your devices: it looks into your sessions and projects and does work for you. It runs on one of your computers with full access and uses the plan of the agent you choose."),
                      symbol: .dosi, tint: TileTint.orange, isOn: Binding(get: { dosi.status.on }, set: dosi.use))
                .accessibilityIdentifier("settings.dosi.on")
        }
    }
}
