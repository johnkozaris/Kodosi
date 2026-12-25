import KodosiDesign
import SwiftUI

struct SettingsView: View {
    @Environment(AppDependencies.self) private var deps

    var body: some View {
        @Bindable var workbench = deps.workbench
        GeometryReader { room in
            SteadyScrollView(page: .top) {
                VStack(alignment: .leading, spacing: 22) {
                    PageHeader(title: "Settings") {}
                    SectionBar(selection: $workbench.settingsSection)
                    Group {
                        switch workbench.settingsSection {
                        case .general: GeneralSettingsView()
                        case .terminal: TerminalSettingsView()
                        case .agents: AgentSettingsView()
                        case .dosi: DosiSettingsView()
                        case .browser: BrowserSettingsView()
                        case .documents: DocumentSettings()
                        case .account: AccountSettingsView()
                        case .shortcuts: ShortcutSettingsView()
                        }
                    }
                    .id(workbench.settingsSection)
                    .id(deps.accountEpoch)
                }
                .padding(.horizontal, room.size.width < 480 ? 14 : 36)
                .padding(.top, 54).padding(.bottom, 90)
                .frame(maxWidth: 760, alignment: .leading).frame(maxWidth: .infinity)
            }
        }
    }
}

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
