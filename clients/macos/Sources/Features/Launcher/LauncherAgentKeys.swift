import KodosiApp
import KodosiBridge
import KodosiDesign
import SwiftUI

/// The account that the agent starts with, and how much of its plan is used.
struct LauncherAccountKey: View {
    let info: AgentInfo
    let new: NewSession
    @Binding var menu: LauncherMenu?
    let change: ((inout AgentPick) -> Void) -> Void

    var body: some View {
        let plan = new.plan
        let account = plan.account
        let onlyDefault = info.accounts.count <= 1 && (account == nil || account?.name == info.program || account?.name == "default")
        let title = (onlyDefault ? nil : account?.title) ?? String(localized: "Account")
        let usage = plan.usage(of: account)
        let loading = account?.usagePending == true
        let help = [account?.identity, usage?.spoken].compactMap(\.self).joined(separator: "\n")
        LauncherKey(
            title: title, open: menu == .account, identifier: "launcher.account",
            label: String(localized: "Account"), help: help.isEmpty ? nil : help,
        ) {
            AccountMark(
                initial: String((account?.identity ?? title).prefix(1)), key: account?.signIn ?? "", signedIn: account?.identity != nil,
                size: usage == nil && !loading ? 16 : 19, usage: usage, loading: loading,
                tint: info.kind.tint(account: info.accounts.firstIndex { $0.name == account?.name }),
            )
        } accessory: {} action: {
            if menu != .account { new.launcher.lookAgain() }
            $menu.toggle(.account)
        }
        .kodosiPopover(isPresented: $menu.shows(.account), alignment: .leading) {
            // Adding an account takes a while, and the person can be somewhere else then.
            AccountMenu(info: info, plan: plan, launcher: new.launcher, close: { if menu == .account { menu = nil } }) { name in
                change { $0.account = name }
            }
        }
    }
}

/// The model of the agent, with its effort, context window and fast mode.
struct LauncherModelKey: View {
    @Environment(\.theme) private var theme
    let info: AgentInfo
    let new: NewSession
    @Binding var menu: LauncherMenu?
    let change: ((inout AgentPick) -> Void) -> Void

    var body: some View {
        let plan = new.plan
        let title = plan.model?.label ?? plan.pick?.model ?? String(localized: "Model")
        let level = plan.efforts.firstIndex { $0.id == plan.pick?.effort }
        let context = plan.context
        LauncherKey(
            title: title,
            value: [title, level.map { plan.efforts[$0].label }, context?.label].compactMap(\.self).joined(separator: ", "),
            loading: info.modelsPending,
            open: menu == .model, identifier: "launcher.model", label: String(localized: "Model and effort"),
        ) {} accessory: {
            if let level {
                EffortBars(level: level, count: plan.efforts.count, height: 10)
                    .transition(AnyTransition.pop)
            }
            if let context {
                Text(verbatim: context.label).foregroundStyle(theme.colors.inkMuted)
                    .transition(AnyTransition.pop)
            }
            if plan.fast {
                Image(icon: .bolt.fill).font(scaled: 9, weight: .bold).foregroundStyle(theme.colors.accent)
                    .transition(AnyTransition.pop)
            }
        } action: {
            $menu.toggle(.model)
        }
        .kodosiPopover(isPresented: $menu.shows(.model), alignment: .leading) {
            ModelPicker(plan, fast: info.fast, identifier: "launcher", close: { menu = nil }, pick: change)
                .task { await new.launcher.askModels(info.agent) }
        }
    }
}

/// What the agent may do on its own, and how much it says.
struct LauncherModesKey: View {
    @Environment(\.theme) private var theme
    let info: AgentInfo
    let new: NewSession
    @Binding var menu: LauncherMenu?

    var body: some View {
        let plan = new.plan
        let permissions = plan.permissions
        let caution = permissions == .unrestricted
        let ownOutput = !plan.outputs.isEmpty && plan.output != info.defaultOutput
        LauncherKey(
            title: ownOutput ? "\(permissions.label) · \(plan.output.label)" : permissions.label, caution: caution, open: menu == .modes,
            identifier: "launcher.modes", label: String(localized: "Permissions"), help: permissions.detail(for: info.kind),
        ) {
            if caution {
                Image(icon: permissions.symbol).font(scaled: 11, weight: .semibold).foregroundStyle(theme.colors.caution)
            }
        } accessory: {} action: {
            $menu.toggle(.modes)
        }
        .kodosiPopover(isPresented: $menu.shows(.modes), alignment: .leading) {
            ModesMenu(info: info, new: new)
        }
    }
}

private struct ModesMenu: View {
    @Environment(\.theme) private var theme
    let info: AgentInfo
    let new: NewSession

    var body: some View {
        let plan = new.plan
        VStack(spacing: 0) {
            if info.permissions.count > 1 {
                ChoiceBar(plan.permissions, of: info.permissions, for: info.kind, identifier: "launcher.permissions") { picked in
                    new.choose { $0.permissions = picked }
                }
            }
            if !plan.outputs.isEmpty {
                if info.permissions.count > 1 {
                    Rectangle().fill(theme.colors.hairline.opacity(0.6)).frame(height: 0.5)
                }
                ChoiceBar(plan.output, of: plan.outputs, identifier: "launcher.output") { picked in new.choose { $0.output = picked } }
            }
        }
        .frame(width: 300)
    }
}
