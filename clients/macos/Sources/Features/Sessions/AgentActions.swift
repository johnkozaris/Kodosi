import KodosiBridge
import KodosiDesign
import SwiftUI

struct AgentActions: View {
    enum Flyout: String {
        case model, permissions, output
    }

    @Environment(AppDependencies.self) private var deps
    @Environment(\.theme) private var theme
    @Environment(\.closePanel) private var close
    let controls: AgentControls
    let stageId: String
    @Binding var flyout: Flyout?

    private var agent: AgentKind {
        controls.agent
    }

    private var live: AgentLive {
        controls.live
    }

    private var current: AgentSettings {
        controls.current
    }

    private var permissions: AgentPermissions? {
        current.permissions
    }

    var body: some View {
        let pending = controls.pending
        if controls.changesAnything || current.output != nil {
            PanelMenuHeader(verbatim: agent.label)
                .task {
                    if controls.changesModel {
                        await controls.loadModels()
                    }
                }
            if controls.changesModel {
                row(.model, Text("Model"), .agent, modelValue, waits: pending.model != nil || pending.effort != nil || pending.context != nil)
                    .kodosiFlyout(isPresented: flyout == .model) { modelFlyout.chromeScope() }
            }
            if live.fast {
                Toggle(isOn: Binding(get: { current.fast ?? false }, set: { deps.sessions.changeAgent(AgentSettings(fast: $0), in: controls.session) })) {
                    HStack(spacing: 9) {
                        Image(icon: .bolt).font(scaled: 12.5, weight: .semibold).foregroundStyle(theme.colors.inkMuted)
                            .frame(width: 18)
                        Text("Fast mode").font(scaled: 13, weight: .medium)
                        if pending.fast != nil { waits }
                    }
                }
                .toggleStyle(KodosiSwitchStyle())
                .padding(.horizontal, 8).frame(height: 30)
                .accessibilityLabel(Text("Fast mode"))
                .accessibilityAddTraits(.isToggle)
                .accessibilityIdentifier("\(stageId).agent.fast")
                .onHover { if $0 { flyout = nil } }
            }
            if !live.permissions.isEmpty {
                row(.permissions, Text("Permissions"), (permissions ?? .ask).symbol, permissions?.label ?? "",
                    waits: pending.permissions != nil, caution: permissions == .unrestricted)
                    .kodosiFlyout(isPresented: flyout == .permissions) { permissionsFlyout.chromeScope() }
            }
            if let output = current.output {
                row(.output, Text("Verbosity"), .lines, output.label, waits: false)
                    .kodosiFlyout(isPresented: flyout == .output) { outputFlyout(output).chromeScope() }
            }
        }
    }

    private var waits: some View {
        Image(icon: .clock).font(scaled: 10, weight: .semibold).foregroundStyle(theme.colors.inkFaint)
            .help(String(localized: "\(agent.label) changes when it finishes its turn."))
            .transition(AnyTransition.pop)
    }

    private func row(
        _ kind: Flyout, _ title: Text, _ icon: KodosiIcon, _ value: String, waits waiting: Bool, caution: Bool = false,
    ) -> some View {
        FlyoutRow(title: title, value: value, identifier: "\(stageId).agent.\(kind.rawValue)",
                  open: Binding(get: { flyout == kind }, set: { flyout = $0 ? kind : flyout == kind ? nil : flyout }))
        { lit in
            Image(icon: icon).font(scaled: 12.5, weight: .semibold)
                .foregroundStyle(caution ? theme.colors.caution : lit ? theme.colors.ink : theme.colors.inkMuted)
        } trailing: {
            if waiting { waits }
            Text(verbatim: value).appTextStyle(.caption).foregroundStyle(theme.colors.inkMuted)
                .lineLimit(1).truncationMode(.middle)
            if kind == .model, let level = effortLevel {
                EffortBars(level: level.index, count: level.count, height: 10)
            }
        }
        .animation(theme.motion.snappy, value: waiting)
    }

    private var modelValue: String {
        guard let name = controls.modelName else { return String(localized: "Default") }
        return controls.context.map { "\(name) · \($0.label)" } ?? name
    }

    private var effortLevel: (index: Int, count: Int)? {
        let levels = controls.efforts
        return levels.firstIndex { $0.id == current.effort }.map { ($0, levels.count) }
    }

    private func change(_ change: AgentSettings) {
        deps.sessions.changeAgent(change, in: controls.session)
        flyout = nil
        close()
    }

    private var modelFlyout: some View {
        VStack(spacing: 0) {
            ModelPicker(
                agent: agent.label, models: controls.models?.models,
                loading: controls.launcher?.loadingModels.contains(agent.rawValue) == true, model: current.model, listsModels: live.model,
                efforts: live.effort ? controls.efforts : [], effort: current.effort,
                contexts: live.context && controls.contexts.count > 1 ? controls.contexts : [], context: current.context,
                auto: false, identifier: "\(stageId).agent", close: { flyout = nil },
            ) { choice in
                switch choice {
                case let .model(model): change(AgentSettings(model: model))
                case let .effort(effort): change(AgentSettings(effort: effort))
                case let .context(context) where context != current.context: change(AgentSettings(context: context))
                case .context, .fast: break
                }
            }
            note(keeps: live.keeps)
        }
        .frame(width: 310)
        .task { await controls.loadModels(ask: true) }
    }

    private var permissionsFlyout: some View {
        let known = controls.launcher?.agent(agent.rawValue)?.permissions ?? []
        return VStack(spacing: 0) {
            ChoiceBar(
                permissions, of: AgentPermissions.allCases.filter { known.contains($0) || live.permissions.contains($0) || $0 == permissions },
                for: agent, identifier: "\(stageId).agent.permissions.modes", refuses: { live.permissions.contains($0) ? nil : onlyAtStart },
            ) { picked in
                if picked != permissions { change(AgentSettings(permissions: picked)) }
            }
            note(keeps: false)
        }
        .frame(width: 300)
    }

    private func outputFlyout(_ output: AgentOutput) -> some View {
        let known = controls.launcher?.agent(agent.rawValue)?.outputs ?? []
        return ChoiceBar(
            output, of: AgentOutput.allCases.filter { known.contains($0) || $0 == output },
            identifier: "\(stageId).agent.output.modes", refusal: onlyAtStart,
        ) { _ in }
            .frame(width: 300)
    }

    private var onlyAtStart: String {
        String(localized: "\(agent.label) takes this only when it starts.")
    }

    @ContentBuilder
    private func note(keeps: Bool) -> some View {
        let busy = controls.session.working || controls.session.needsUser
        if busy || keeps {
            Text(verbatim: [
                busy ? String(localized: "\(agent.label) changes when it finishes its turn.") : nil,
                keeps ? String(localized: "\(agent.label) also keeps the model, effort and fast mode the next time it starts.") : nil,
            ].compactMap(\.self).joined(separator: " "))
                .appTextStyle(.footnote).foregroundStyle(theme.colors.inkMuted)
                .fixedSize(horizontal: false, vertical: true)
                .frame(maxWidth: .infinity, alignment: .leading)
                .padding(.horizontal, 14).padding(.bottom, 12)
        }
    }
}
