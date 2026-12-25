import KodosiBridge
import KodosiDesign
import SwiftUI

/// What the agent of a session works with, and what a person can change of it while it runs.
struct LiveAgentRows: View {
    @Environment(SessionStore.self) private var sessions
    let controls: AgentControls

    private var agent: AgentKind {
        controls.agent
    }

    private var live: AgentLive {
        controls.live
    }

    private var current: AgentSettings {
        controls.current
    }

    private var pending: AgentSettings {
        controls.pending
    }

    var body: some View {
        if controls.changesAnything {
            ListGroup(
                title: "\(agent.label)",
                footer: live.keeps ? "\(agent.label) also keeps the model, effort and fast mode the next time it starts." : nil,
            ) {
                modelRows
                if live.fast {
                    fastRow
                }
                if !live.permissions.isEmpty {
                    permissionsRow
                }
            }
        }
    }

    private var modelRows: some View {
        ModelRows(
            agent: agent, models: controls.models?.models, loading: controls.loadsModels, model: current.model,
            listsModels: live.model && controls.launcher != nil && controls.models?.models.isEmpty != true,
            efforts: live.effort ? controls.efforts : [], effort: current.effort,
            contexts: live.context && controls.contexts.count > 1 ? controls.contexts : [], context: current.context,
            auto: false, pending: pending, identifier: "terminal.menu", askModels: { await controls.launcher?.askModels(agent.rawValue) },
        ) { choice in
            switch choice {
            case let .model(model): change(AgentSettings(model: model))
            case let .effort(effort): change(AgentSettings(effort: effort))
            case let .context(context): change(AgentSettings(context: context))
            }
        }
    }

    private var fastRow: some View {
        SwitchRow(
            String(localized: "Fast mode"),
            subtitle: ModelRows.note(waits: pending.fast != nil) ?? String(localized: "Answers faster and costs more."), symbol: .bolt,
            tint: agent.tint, isOn: Binding(get: { current.fast ?? false }, set: { change(AgentSettings(fast: $0)) }),
        )
        .accessibilityIdentifier("terminal.menu.fast")
    }

    private var permissionsRow: some View {
        let permissions = current.permissions
        let offered = AgentPermissions.allCases.filter { live.permissions.contains($0) || $0 == permissions }
        let label = { (permissions: AgentPermissions?) in permissions?.label ?? String(localized: "Default") }
        return ChoiceRow(
            title: String(localized: "Permissions"),
            subtitle: ModelRows.note(waits: pending.permissions != nil) ?? permissions?.detail(for: agent), value: label(permissions),
            values: (permissions == nil ? [nil] : []) + offered, selection: permissions, label: label,
            choose: { change(AgentSettings(permissions: $0)) },
            leading: {
                IconTile(symbol: (permissions ?? .ask).symbol, tint: permissions == .unrestricted ? TileTint.amber : agent.tint, size: 28)
            },
        )
        .accessibilityIdentifier("terminal.menu.permissions")
    }

    private func change(_ change: AgentSettings) {
        sessions.changeAgent(change, in: controls.session)
    }
}

extension View {
    func loadsAgentModels(of session: RuntimeSession) -> some View {
        modifier(AgentModelsLoader(session: session))
    }
}

private struct AgentModelsLoader: ViewModifier {
    @Environment(AppModel.self) private var model
    let session: RuntimeSession

    func body(content: Content) -> some View {
        content.task(id: session.program) {
            guard session.canControl, let launcher = model.launcher(of: session) else { return }
            await launcher.look(models: session.agent.rawValue)
        }
    }
}
