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
            Picker(selection: choice(current.model ?? "") { AgentSettings(model: $0) }) {
                ForEach(modelChoices) { option in
                    Text(verbatim: option.label).tag(option.id)
                }
            } label: {
                Label("Model", icon: .agent)
                Text(verbatim: shown(controls.modelName ?? String(localized: "Default"), waits: pending.model != nil))
            }
            .pickerStyle(.menu)
            .accessibilityIdentifier("terminal.menu.model")
        }
        if !effortLevels.isEmpty {
            Picker(selection: choice(current.effort ?? "") { AgentSettings(effort: $0) }) {
                ForEach(effortLevels) { level in
                    Text(verbatim: level.label).tag(level.id)
                }
            } label: {
                Label("Effort", icon: .gauge)
                Text(verbatim: shown(effortLevels.first { $0.id == current.effort }?.label ?? "", waits: pending.effort != nil))
            }
            .pickerStyle(.menu)
            .accessibilityIdentifier("terminal.menu.effort")
        }
        if live.context, controls.contexts.count > 1 {
            Picker(selection: choice(current.context ?? "") { AgentSettings(context: $0) }) {
                ForEach(controls.contexts) { context in
                    Text(verbatim: context.label).tag(context.id)
                }
            } label: {
                Label("Context window", icon: .chip)
                Text(verbatim: shown(controls.context?.label ?? "", waits: pending.context != nil))
            }
            .pickerStyle(.menu)
            .accessibilityIdentifier("terminal.menu.context")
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
            Picker(selection: choice(permissions?.rawValue ?? "") { AgentSettings(permissions: AgentPermissions(rawValue: $0)) }) {
                ForEach(options, id: \.self) { option in
                    Text(verbatim: option.label).tag(option.rawValue)
                }
            } label: {
                Label("Permissions", icon: (permissions ?? .ask).symbol)
                Text(verbatim: shown(permissions?.label ?? "", waits: pending.permissions != nil))
            }
            .pickerStyle(.menu)
            .accessibilityIdentifier("terminal.menu.permissions")
        }
        if live.keeps {
            Text("\(agent.label) also keeps the model, effort and fast mode the next time it starts.")
        }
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
