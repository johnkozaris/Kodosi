import KodosiBridge
import KodosiDesign
import SwiftUI

/// What the chosen agent starts with.
struct AgentRows: View {
    let draft: NewSession
    let agent: AgentInfo

    private var plan: LaunchPlan {
        draft.plan
    }

    private var launcher: LauncherState {
        draft.launcher
    }

    var body: some View {
        if agent.accounts.count > 1 || agent.addsAccounts {
            accountRow
        } else if let limit = plan.usage(of: plan.account) {
            SheetRow(title: limit.window) {
                UsageRing(limit: limit).frame(width: 24, height: 24)
            } trailing: {
                UsagePercent(limit: limit)
            }
            .accessibilityElement(children: .ignore)
            .accessibilityLabel(Text(verbatim: limit.spoken))
            .accessibilityIdentifier("terminals.new.usage")
        }
        if plan.listsModels {
            modelRow
        }
        if !plan.efforts.isEmpty {
            effortRow
        }
        if !plan.contexts.isEmpty {
            contextRow
        }
        if agent.fast {
            fastRow
        }
        if agent.chat, !draft.chatOnly {
            viewRow
        }
        if agent.permissions.count > 1 {
            permissionsRow
        }
        if !plan.outputs.isEmpty {
            outputRow
        }
    }

    private var accountRow: some View {
        let account = plan.account
        let title = account?.title ?? ""
        return ChoiceRow(
            title: String(localized: "Account"), subtitle: account?.identity ?? String(localized: "Signs in when it starts"),
            value: title, values: agent.accounts.map(\.name), selection: account?.name ?? "",
            label: { name in agent.accounts.first { $0.name == name }?.title ?? name },
            choose: { name in draft.choose { $0.account = name } },
            leading: {
                PersonAvatar(name: title, key: account?.signIn, size: 28,
                             color: agent.kind.tint(account: agent.accounts.firstIndex { $0.name == account?.name }))
            },
        )
        .accessibilityIdentifier("terminals.new.account")
    }

    private var modelRow: some View {
        let ids: [String?] = [nil] + (plan.models?.models.map(\.id) ?? [plan.pick?.model].compactMap(\.self))
        let label = { (id: String?) in
            id.map { id in plan.models?.models.first { $0.id == id }?.label ?? id } ?? String(localized: "Default")
        }
        return ChoiceRow(
            title: String(localized: "Model"), value: label(plan.pick?.model),
            loading: agent.modelsPending,
            values: ids, selection: plan.pick?.model, label: label,
            choose: { model in draft.choose { $0.model = model } },
            actions: plan.models == nil ? [ChoiceAction(
                id: "terminals.new.models", title: String(localized: "Load models"),
                disabled: agent.modelsPending,
            ) { Task { await launcher.askModels(agent.agent) } }] : [],
            leading: { IconTile(symbol: .agent, tint: agent.kind.tint, size: 28) },
        )
        .accessibilityIdentifier("terminals.new.model")
    }

    private var effortRow: some View {
        let level = plan.efforts.firstIndex { $0.id == plan.pick?.effort }
        let label = { (id: String?) in id.map { id in plan.efforts.first { $0.id == id }?.label ?? id } ?? String(localized: "Auto") }
        return ChoiceRow(
            title: String(localized: "Effort"), value: label(plan.pick?.effort), values: [nil] + plan.efforts.map(\.id),
            selection: plan.pick?.effort, label: label, choose: { effort in draft.choose { $0.effort = effort } },
            leading: { IconTile(symbol: .gauge, tint: TileTint.amber, size: 28) },
            accessory: {
                if let level {
                    EffortBars(level: level, count: plan.efforts.count, height: 12).transition(AnyTransition.pop)
                }
            },
        )
        .accessibilityIdentifier("terminals.new.effort")
    }

    private var contextRow: some View {
        let label = { (id: String?) in id.map { id in plan.contexts.first { $0.id == id }?.label ?? id } ?? String(localized: "Auto") }
        return ChoiceRow(
            title: String(localized: "Context window"),
            subtitle: plan.context?.costsMore == true ? String(localized: "Costs more with this model.") : nil,
            value: label(plan.pick?.context), values: [nil] + plan.contexts.map(\.id), selection: plan.pick?.context, label: label,
            choose: { context in draft.choose { $0.context = context } },
            leading: { IconTile(symbol: .chip, tint: TileTint.blue, size: 28) },
        )
        .accessibilityIdentifier("terminals.new.context")
    }

    private var fastRow: some View {
        SwitchRow(
            String(localized: "Fast mode"), subtitle: String(localized: "Answers faster and costs more."), symbol: .bolt,
            tint: agent.kind.tint, isOn: Binding(get: { plan.fast }, set: { fast in draft.choose { $0.fast = fast } }),
        )
        .accessibilityIdentifier("terminals.new.fast")
    }

    private var permissionsRow: some View {
        let permissions = plan.permissions
        return ChoiceRow(
            title: String(localized: "Permissions"), subtitle: permissions.detail(for: agent.kind), value: permissions.label,
            values: agent.permissions, selection: permissions, label: \.label,
            choose: { permissions in draft.choose { $0.permissions = permissions } },
            leading: {
                IconTile(symbol: permissions.symbol, tint: permissions == .unrestricted ? TileTint.amber : agent.kind.tint, size: 28)
            },
        )
        .accessibilityIdentifier("terminals.new.permissions")
    }

    private var viewRow: some View {
        let face = SessionFace(chat: plan.chat)
        return ChoiceRow(
            title: String(localized: "Opens in"), subtitle: face.opening(ownChat: agent.ownChat), value: face.label, values: [false, true],
            selection: plan.chat, label: { SessionFace(chat: $0).label },
            choose: { chat in draft.choose { $0.chat = chat } },
            leading: { IconTile(symbol: face.symbol, tint: agent.kind.tint, size: 28) },
        )
        .accessibilityIdentifier("terminals.new.view")
    }

    private var outputRow: some View {
        ChoiceRow(
            title: String(localized: "Verbosity"), subtitle: plan.output.detail, value: plan.output.label,
            values: plan.outputs, selection: plan.output, label: \.label,
            choose: { output in draft.choose { $0.output = output } },
            leading: { IconTile(symbol: .lines, tint: TileTint.graphite, size: 28) },
        )
        .accessibilityIdentifier("terminals.new.output")
    }
}
