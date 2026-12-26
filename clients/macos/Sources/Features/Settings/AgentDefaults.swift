import KodosiBridge
import KodosiDesign
import SwiftUI

struct AgentDefaults: View {
    @Environment(AppDependencies.self) private var deps
    let info: AgentInfo
    @State private var choosesAccount = false
    @State private var choosesModel = false

    private var launcher: LauncherState {
        deps.launcher
    }

    private var plan: LaunchPlan {
        LaunchPlan(launcher: launcher, agent: info.agent)
    }

    var body: some View {
        let plan = plan
        ListGroup(footer: "New sessions start with these. What you choose in the launcher changes them too.") {
            if info.accounts.count > 1 {
                account(plan)
            }
            if plan.listsModels || !plan.efforts.isEmpty {
                model(plan)
            }
            if info.fast {
                SwitchRow(String(localized: "Fast mode"), subtitle: String(localized: "Answers faster and costs more."),
                          symbol: .bolt, tint: TileTint.orange, isOn: Binding(get: { plan.fast }, set: { fast in choosePick { $0.fast = fast } }))
                    .accessibilityIdentifier("settings.agents.fast")
            }
            if info.chat {
                let face = SessionFace(chat: plan.chat)
                ChoiceSetting(String(localized: "Opens in"), subtitle: face.opening(ownChat: info.ownChat), symbol: .chat, tint: TileTint.blue, selection: picked(plan.chat) { $0.chat = $1 },
                              options: [SessionFace.terminal, .chat].map { SegmentOption(value: $0 == .chat, title: $0.label) },
                              identifier: "settings.agents.view")
            }
            if info.permissions.count > 1 {
                ChoiceSetting(String(localized: "Permissions"), subtitle: plan.permissions.detail(for: info.kind),
                              symbol: .shieldLock, tint: TileTint.amber, selection: picked(plan.permissions) { $0.permissions = $1 },
                              options: info.permissions.map { SegmentOption(value: $0, title: $0.label) }, identifier: "settings.agents.permissions")
            }
            if !plan.outputs.isEmpty {
                ChoiceSetting(String(localized: "Verbosity"), subtitle: plan.output.detail, symbol: .align, tint: TileTint.teal, selection: picked(plan.output) { $0.output = $1 },
                              options: plan.outputs.map { SegmentOption(value: $0, title: $0.label) }, identifier: "settings.agents.output")
            }
        }
        .task(id: info.agent) { await launcher.look(models: info.agent) }
    }

    private func account(_ plan: LaunchPlan) -> some View {
        let account = plan.account
        let title = account?.title ?? ""
        return ListRow(title: String(localized: "Account"), subtitle: account?.identity ?? String(localized: "Signs in when it starts")) {
            AccountMark(
                initial: String(title.prefix(1)), key: account?.signIn ?? "", signedIn: account?.identity != nil, size: 28,
                tint: info.kind.tint(account: info.accounts.firstIndex { $0.name == account?.name }),
            )
        } trailing: {
            ChoiceButton(title: title, open: $choosesAccount, identifier: "settings.agents.account", label: String(localized: "Account")) {
                PickerList(
                    rows: PickerRow.accounts(of: info, current: account?.name) { name in
                        choosePick { $0.account = name }
                        choosesAccount = false
                    },
                    identifier: "settings.agents.list.account", width: 330, close: { choosesAccount = false },
                )
            }
        }
    }

    private func model(_ plan: LaunchPlan) -> some View {
        let title = plan.model?.label ?? plan.pick?.model ?? String(localized: "Default")
        let level = plan.efforts.firstIndex { $0.id == plan.pick?.effort }
        let context = plan.context
        return ListRow(String(localized: "Model"), symbol: .chip, tint: TileTint.purple) {
            ChoiceButton(
                title: title,
                value: [title, level.map { plan.efforts[$0].label }, context?.label].compactMap(\.self).joined(separator: ", "),
                note: context?.label, loading: info.modelsPending, bars: level.map { (level: $0, count: plan.efforts.count) },
                open: $choosesModel, identifier: "settings.agents.model", label: String(localized: "Model and effort"),
            ) {
                ModelPicker(plan, identifier: "settings.agents", close: { choosesModel = false }, pick: choosePick)
                    .task { await launcher.askModels(info.agent) }
            }
        }
    }

    private func picked<Value: Equatable>(_ current: Value, _ change: @escaping (inout AgentPick, Value) -> Void) -> Binding<Value> {
        Binding { current } set: { value in
            if value != current { choosePick { change(&$0, value) } }
        }
    }

    private func choosePick(_ change: (inout AgentPick) -> Void) {
        guard var pick = plan.pick else { return }
        change(&pick)
        launcher.choose(.pick(pick))
    }
}

private struct ChoiceButton<Content: View>: View {
    @Environment(\.theme) private var theme
    let title: String
    var value: String?
    var note: String?
    var loading = false
    var bars: (level: Int, count: Int)?
    @Binding var open: Bool
    let identifier: String
    let label: String
    @ContentBuilder let content: () -> Content

    var body: some View {
        Button { open.toggle() } label: {
            HStack(spacing: 8) {
                Text(verbatim: title).lineLimit(1).shimmer(loading)
                if let bars {
                    EffortBars(level: bars.level, count: bars.count, height: 10).transition(AnyTransition.pop)
                }
                if let note {
                    Text(verbatim: note).foregroundStyle(theme.colors.inkMuted).transition(AnyTransition.pop)
                }
                Image(icon: .chevrons).font(scaled: 9, weight: .bold).foregroundStyle(theme.colors.inkFaint)
            }
        }
        .buttonStyle(.kodosi(.secondary))
        .animation(theme.motion.spring, value: title)
        .accessibilityLabel(Text(verbatim: label))
        .accessibilityValue(Text(verbatim: value ?? title))
        .accessibilityIdentifier(identifier)
        .kodosiPopover(isPresented: $open, alignment: .trailing, content: content)
    }
}
