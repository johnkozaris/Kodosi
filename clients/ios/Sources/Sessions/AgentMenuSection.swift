import KodosiBridge
import KodosiDesign
import SwiftUI

struct AgentMenuSection: View {
    @Environment(AppModel.self) private var model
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

    private var modelChoices: [AgentModel] {
        live.model ? controls.models?.models ?? [] : []
    }

    private var effortLevels: [AgentOption] {
        live.effort ? controls.efforts : []
    }

    var body: some View {
        if controls.changesAnything {
            Section(agent.label) {
                rows
            }
        }
    }

    @ContentBuilder
    private var rows: some View {
        let pending = controls.pending
        if live.model, controls.models == nil, let launcher = controls.launcher {
            Button {
                Task { await controls.loadModels(ask: true) }
            } label: {
                Label("Load models", icon: .agent)
            }
            .disabled(launcher.loadingModels.contains(agent.rawValue))
            .accessibilityIdentifier("terminal.menu.models")
        }
        if !modelChoices.isEmpty {
            picker("Model", .agent, modelChoices.map { ($0.id, $0.label) }, current.model, shown: controls.modelName ?? String(localized: "Default"),
                   waits: pending.model != nil, identifier: "terminal.menu.model") { AgentSettings(model: $0) }
        }
        if !effortLevels.isEmpty {
            picker("Effort", .gauge, effortLevels.map { ($0.id, $0.label) }, current.effort, waits: pending.effort != nil,
                   identifier: "terminal.menu.effort") { AgentSettings(effort: $0) }
        }
        if live.context, controls.contexts.count > 1 {
            picker("Context window", .chip, controls.contexts.map { ($0.id, $0.label) }, current.context, waits: pending.context != nil,
                   identifier: "terminal.menu.context") { AgentSettings(context: $0) }
            if controls.context?.costsMore == true {
                Text("Costs more with this model.")
            }
        }
        if live.fast {
            Toggle(isOn: choice(current.fast ?? false) { AgentSettings(fast: $0) }) {
                Label(shown(String(localized: "Fast mode"), waits: pending.fast != nil), icon: .bolt)
            }
            .accessibilityIdentifier("terminal.menu.fast")
        }
        if !live.permissions.isEmpty {
            let permissions = current.permissions
            let options = AgentPermissions.allCases.filter { live.permissions.contains($0) || $0 == permissions }
            picker("Permissions", (permissions ?? .ask).symbol, options.map { ($0.rawValue, $0.label) }, permissions?.rawValue,
                   waits: pending.permissions != nil, identifier: "terminal.menu.permissions")
            { AgentSettings(permissions: AgentPermissions(rawValue: $0)) }
        }
        if live.keeps {
            Text("\(agent.label) also keeps the model, effort and fast mode the next time it starts.")
        }
    }

    private func picker(
        _ title: LocalizedStringKey, _ icon: KodosiIcon, _ options: [(id: String, label: String)], _ current: String?, shown name: String? = nil,
        waits: Bool, identifier: String, change: @escaping (String) -> AgentSettings,
    ) -> some View {
        Picker(selection: choice(current ?? "", change: change)) {
            ForEach(options, id: \.id) { Text(verbatim: $0.label).tag($0.id) }
        } label: {
            Label(title, icon: icon)
            Text(verbatim: shown(name ?? options.first { $0.id == current }?.label ?? "", waits: waits))
        }
        .pickerStyle(.menu)
        .accessibilityIdentifier(identifier)
    }

    private func shown(_ value: String, waits: Bool) -> String {
        waits ? String(localized: "\(value), after this turn") : value
    }

    private func choice<Value: Equatable & Sendable>(_ current: Value, change: @escaping (Value) -> AgentSettings) -> Binding<Value> {
        Binding(get: { current }, set: { picked in
            if picked != current {
                model.sessions.changeAgent(change(picked), in: controls.session)
            }
        })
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
            await launcher.refresh()
            await launcher.loadModels(session.agent.rawValue)
        }
    }
}
