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
        ModelRows(
            agent: agent.kind, models: plan.models?.models, loading: agent.modelsPending, model: plan.pick?.model, listsModels: plan.listsModels,
            efforts: plan.efforts, effort: plan.pick?.effort, contexts: plan.contexts, context: plan.pick?.context, auto: true,
            identifier: "terminals.new", askModels: { await launcher.askModels(agent.agent) },
        ) { choice in
            draft.choose { pick in
                switch choice {
                case let .model(model): pick.model = model
                case let .effort(effort): pick.effort = effort
                case let .context(context): pick.context = context
                }
            }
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
