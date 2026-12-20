import KodosiDesign
import SwiftUI

struct SettingsView: View {
    @Environment(AppDependencies.self) private var deps

    var body: some View {
        @Bindable var workbench = deps.workbench
        GeometryReader { room in
            SteadyScrollView {
                VStack(alignment: .leading, spacing: 22) {
                    PageHeader(title: "Settings") {}
                    SectionBar(selection: $workbench.settingsSection)
                    Group {
                        switch workbench.settingsSection {
                        case .general: GeneralSettingsView()
                        case .terminal: TerminalSettingsView()
                        case .agents: AgentSettingsView()
                        case .dosi: DosiSettingsView().id(deps.accountEpoch)
                        case .browser: BrowserSettingsView()
                        case .documents: DocumentSettingsView()
                        case .account: AccountSettingsView()
                        case .shortcuts: ShortcutSettingsView()
                        }
                    }
                    .id(workbench.settingsSection)
                }
                .padding(.horizontal, room.size.width < 480 ? 14 : 36)
                .padding(.top, 54).padding(.bottom, 90)
                .frame(maxWidth: 760, alignment: .leading).frame(maxWidth: .infinity)
            }
        }
    }
}

extension SegmentedPill {
    func fittingSettingsRow(_ title: LocalizedStringKey) -> some View {
        ViewThatFits(in: .horizontal) {
            fixedSize()
            MenuPicker(title: title, selection: $selection, values: options.map(\.value), label: { value in
                options.first { $0.value == value }?.title ?? ""
            }, identifier: identifier)
        }
    }
}
