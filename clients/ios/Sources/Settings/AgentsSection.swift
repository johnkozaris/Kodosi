import KodosiBridge
import KodosiDesign
import SwiftUI

struct AgentsSection: View {
    @Environment(AppModel.self) private var model

    private var launchers: [LauncherState] {
        model.account.computers.map { model.launcher(for: $0.deviceId) }
    }

    var body: some View {
        let launchers = launchers
        let views = Set(launchers.flatMap { launcher in
            launcher.installed.filter(\.chat).map { launcher.choice.pick($0.agent).chat }
        })
        let view = views.count == 1 ? views.first.map(SessionFace.init(chat:)) : nil
        if !views.isEmpty {
            ListGroup {
                ChoiceSetting(
                    String(localized: "Agents open in"), subtitle: view?.opening(ownChat: false) ?? String(localized: "Not the same for every agent."),
                    symbol: .agents, tint: TileTint.blue, selection: Binding { view?.rawValue ?? "" } set: { picked in
                        if picked != view?.rawValue { launchers.forEach { $0.choose(.view(chat: picked == SessionFace.chat.rawValue)) } }
                    },
                    options: [SessionFace.terminal, .chat].map { SegmentOption(value: $0.rawValue, title: $0.label) }, identifier: "settings.agents.view",
                )
            }
        }
    }
}
