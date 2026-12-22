import KodosiBridge
import KodosiDesign
import SwiftUI

/// One choice out of a few in a popover, and what the one under the pointer means.
struct ChoiceBar<Value: Hashable>: View {
    struct Option: Identifiable {
        let id: String
        let value: Value
        let label: String
        var detail = ""
        /// How far up a scale it is. Its segment then shows a bar, and its name stands above.
        var height: Double?
        var caution = false
        var enabled = true
    }

    @Environment(\.theme) private var theme
    @Namespace private var thumb
    let title: String
    let identifier: String
    let options: [Option]
    let current: Value?
    let pick: (Value) -> Void
    @State private var hovered: String?

    private var shown: Option? {
        options.first { $0.id == hovered } ?? options.first { $0.value == current }
    }

    private var scale: Bool {
        options.contains { $0.height != nil }
    }

    var body: some View {
        VStack(alignment: .leading, spacing: 8) {
            HStack {
                Text(verbatim: title).appTextStyle(.caption).foregroundStyle(theme.colors.inkFaint)
                Spacer()
                if scale {
                    Text(verbatim: shown.map { $0.detail.isEmpty ? $0.label : $0.detail } ?? "").appTextStyle(.footnote).fontWeight(.medium).foregroundStyle(theme.colors.inkMuted)
                        .contentTransition(.interpolate)
                }
            }
            HStack(spacing: 2) {
                ForEach(options) { segment($0) }
            }
            .padding(3)
            .wellCapsule()
            .animation(theme.motion.snappy, value: current)
            if !scale, options.contains(where: { !$0.detail.isEmpty }) {
                Text(verbatim: shown?.detail ?? " ")
                    .appTextStyle(.footnote).foregroundStyle(theme.colors.inkMuted)
                    .fixedSize(horizontal: false, vertical: true)
                    .frame(maxWidth: .infinity, alignment: .leading)
                    .contentTransition(.interpolate)
            }
        }
        .animation(theme.motion.hover, value: shown?.id)
        .padding(.horizontal, 14).padding(.top, 10).padding(.bottom, 12)
        .accessibilityElement(children: .contain)
        .accessibilityLabel(Text(verbatim: title))
        .accessibilityIdentifier(identifier)
    }

    private func segment(_ option: Option) -> some View {
        let selected = option.value == current
        let ink = !option.enabled ? theme.colors.inkFaint : selected ? theme.colors.ink : theme.colors.inkMuted
        return Button {
            if option.enabled { pick(option.value) }
        } label: {
            Group {
                if let height = option.height {
                    let reached = options.first { $0.value == current }?.height.map { height <= $0 } == true
                    RoundedRectangle(cornerRadius: 1.5, style: .continuous)
                        .fill(reached ? theme.colors.accent : theme.colors.ink.opacity(0.22))
                        .frame(width: 6, height: 5 + 11 * height)
                        .frame(height: 18, alignment: .bottom)
                } else {
                    Text(verbatim: option.label).appTextStyle(.caption).padding(.horizontal, 6)
                        .foregroundStyle(selected && option.caution ? theme.colors.caution : ink)
                }
            }
            .frame(minWidth: 30, maxWidth: scale && option.height == nil ? nil : .infinity)
            .frame(height: 26)
            .background {
                if selected {
                    RaisedBackground(shape: Capsule(), fill: theme.colors.raised, elevation: .resting)
                        .matchedGeometryEffect(id: "thumb", in: thumb)
                }
            }
            .contentShape(Capsule())
        }
        .buttonStyle(PressScaleStyle(scale: option.enabled ? 0.95 : 1))
        .onHover { inside in
            if inside {
                hovered = option.id
            } else if hovered == option.id {
                hovered = nil
            }
        }
        .accessibilityLabel(Text(verbatim: option.label))
        .accessibilityHint(Text(verbatim: option.detail))
        .accessibilityAddTraits(selected ? [.isButton, .isSelected] : .isButton)
        .accessibilityIdentifier("\(identifier).\(AccessibilityIdentifier.token(option.id))")
    }
}

/// The models of an agent, with the effort and the context window of the chosen one. `auto` leaves each to the agent.
struct ModelPicker: View {
    enum Choice {
        case model(String?), effort(String?), context(String?), fast(Bool)
    }

    private static let own = "menu.default"

    @Environment(\.theme) private var theme
    let agent: String
    let models: [AgentModel]?
    let loading: Bool
    let model: String?
    var listsModels = true
    let efforts: [AgentOption]
    let effort: String?
    let contexts: [ModelContext]
    let context: String?
    var fast: Bool?
    let auto: Bool
    /// The list, the effort and the context window have their own names in it.
    let identifier: String
    let close: () -> Void
    let choose: (Choice) -> Void

    var body: some View {
        VStack(spacing: 0) {
            if listsModels {
                PickerList(rows: rows, identifier: "\(identifier).models", width: 310, close: close)
            }
            if !efforts.isEmpty {
                hairline
                ChoiceBar(
                    title: String(localized: "Effort"), identifier: "\(identifier).effort",
                    options: own(String(localized: "Model's own level")) + efforts.enumerated().map { index, level in
                        .init(id: level.id, value: level.id, label: level.label, height: Double(index) / Double(max(efforts.count - 1, 1)))
                    },
                    current: .some(effort),
                ) { choose(.effort($0)) }
            }
            if !contexts.isEmpty {
                hairline
                ChoiceBar(
                    title: String(localized: "Context window"), identifier: "\(identifier).context",
                    options: own(String(localized: "Model's own window")) + contexts.map {
                        .init(id: $0.id, value: $0.id, label: $0.label, detail: $0.costsMore ? String(localized: "Costs more with this model.") : " ")
                    },
                    current: .some(context),
                ) { choose(.context($0)) }
            }
            if let fast {
                hairline
                Toggle(isOn: Binding(get: { fast }, set: { choose(.fast($0)) })) {
                    VStack(alignment: .leading, spacing: 2) {
                        Text("Fast mode").appTextStyle(.caption).foregroundStyle(theme.colors.inkFaint)
                        Text("Answers faster and costs more.").appTextStyle(.footnote).foregroundStyle(theme.colors.inkMuted)
                            .fixedSize(horizontal: false, vertical: true)
                    }
                }
                .padding(.horizontal, 14).padding(.top, 10).padding(.bottom, 12)
                .accessibilityIdentifier("\(identifier).fast")
            }
        }
        .frame(width: 310)
    }

    private func own(_ detail: String) -> [ChoiceBar<String?>.Option] {
        auto ? [.init(id: Self.own, value: nil, label: String(localized: "Auto"), detail: detail)] : []
    }

    private var hairline: some View {
        Rectangle().fill(theme.colors.hairline.opacity(0.6)).frame(height: 0.5)
    }

    private var rows: [PickerRow] {
        let unknown = models == nil ? [PickerRow(
            id: "menu.models", title: loading ? String(localized: "Asking \(agent) for its models") : String(localized: "\(agent) lists no models"), pick: nil,
        )] : []
        let own = auto ? [PickerRow(id: Self.own, title: String(localized: "Default"), current: model == nil) { choose(.model(nil)) }] : []
        return own + unknown + (models ?? []).map { option in
            PickerRow(
                id: option.id, title: option.label,
                subtitle: option.label.caseInsensitiveCompare(option.id) == .orderedSame ? nil : option.id,
                current: option.id == model,
            ) { choose(.model(option.id)) }
        }
    }
}

extension ModelPicker {
    /// What a new session of an agent starts with.
    init(_ plan: LaunchPlan, loading: Bool, fast: Bool = false, identifier: String, close: @escaping () -> Void, pick: @escaping ((inout AgentPick) -> Void) -> Void) {
        self.init(
            agent: plan.info?.kind.label ?? "", models: plan.models?.models, loading: loading, model: plan.modelId,
            efforts: plan.efforts, effort: plan.effortId, contexts: plan.contexts, context: plan.contextId, fast: fast ? plan.fast : nil,
            auto: true, identifier: identifier, close: close,
        ) { choice in
            pick { pick in
                switch choice {
                case let .model(model): pick.model = model
                case let .effort(effort): pick.effort = effort
                case let .context(context): pick.context = context
                case let .fast(fast): pick.fast = fast
                }
            }
            close()
        }
    }
}

extension ChoiceBar where Value == AgentPermissions {
    init(_ permissions: AgentPermissions?, of options: [AgentPermissions], for agent: AgentKind, identifier: String,
         refuses: @escaping (AgentPermissions) -> String? = { _ in nil }, pick: @escaping (AgentPermissions) -> Void)
    {
        self.init(
            title: String(localized: "Permissions"), identifier: identifier,
            options: options.map { option in
                let refusal = refuses(option)
                return Option(id: option.rawValue, value: option, label: option.label, detail: option == permissions ? option.detail(for: agent) : refusal ?? option.detail(for: agent),
                              caution: option == .unrestricted, enabled: refusal == nil)
            },
            current: permissions, pick: pick,
        )
    }
}

extension ChoiceBar where Value == AgentOutput {
    init(_ output: AgentOutput, of options: [AgentOutput], identifier: String, refusal: String? = nil, pick: @escaping (AgentOutput) -> Void) {
        self.init(
            title: String(localized: "Verbosity"), identifier: identifier,
            options: options.map { Option(id: $0.rawValue, value: $0, label: $0.label, detail: $0 == output ? $0.detail : refusal ?? $0.detail, enabled: refusal == nil) },
            current: output, pick: pick,
        )
    }
}
