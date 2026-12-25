import KodosiBridge
import KodosiDesign
import SwiftUI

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
    let efforts: [AgentEffort]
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
    init(_ plan: LaunchPlan, fast: Bool = false, identifier: String, close: @escaping () -> Void, pick: @escaping ((inout AgentPick) -> Void) -> Void) {
        self.init(
            agent: plan.info?.kind.label ?? "", models: plan.models?.models, loading: plan.info?.modelsPending == true, model: plan.pick?.model,
            efforts: plan.efforts, effort: plan.pick?.effort, contexts: plan.contexts, context: plan.pick?.context, fast: fast ? plan.fast : nil,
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
