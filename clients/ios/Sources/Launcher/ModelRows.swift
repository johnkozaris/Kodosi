import KodosiBridge
import KodosiDesign
import SwiftUI

/// The model of an agent, with the effort and the context window of the chosen one. `auto` leaves each to the agent.
struct ModelRows: View {
    enum Choice {
        case model(String?), effort(String?), context(String?)
    }

    let agent: AgentKind
    let models: [AgentModel]?
    let loading: Bool
    let model: String?
    let listsModels: Bool
    let efforts: [AgentEffort]
    let effort: String?
    let contexts: [ModelContext]
    let context: String?
    let auto: Bool
    /// The changes that wait for the end of the turn.
    var pending = AgentSettings()
    /// Each row has its own name in it.
    let identifier: String
    let askModels: () async -> Void
    let choose: (Choice) -> Void

    var body: some View {
        if listsModels {
            modelRow
        }
        if !efforts.isEmpty {
            effortRow
        }
        if !contexts.isEmpty {
            contextRow
        }
    }

    private var modelRow: some View {
        let label = { (id: String?) in id.map { id in models?.first { $0.id == id }?.label ?? id } ?? String(localized: "Default") }
        return ChoiceRow(
            title: String(localized: "Model"), subtitle: Self.note(waits: pending.model != nil), value: label(model), loading: loading,
            values: values(models?.map(\.id) ?? [], with: model), selection: model, label: label, choose: { choose(.model($0)) },
            actions: models == nil ? [ChoiceAction(
                id: "\(identifier).models", title: String(localized: "Load models"), disabled: loading,
            ) { Task { await askModels() } }] : [],
            leading: { IconTile(symbol: .agent, tint: agent.tint, size: 28) },
        )
        .accessibilityIdentifier("\(identifier).model")
    }

    private var effortRow: some View {
        let level = efforts.firstIndex { $0.id == effort }
        let label = { (id: String?) in id.map { id in efforts.first { $0.id == id }?.label ?? id } ?? String(localized: "Auto") }
        return ChoiceRow(
            title: String(localized: "Effort"), subtitle: Self.note(waits: pending.effort != nil), value: label(effort),
            values: values(efforts.map(\.id), with: effort), selection: effort, label: label, choose: { choose(.effort($0)) },
            leading: { IconTile(symbol: .gauge, tint: TileTint.amber, size: 28) },
            accessory: {
                if let level {
                    EffortBars(level: level, count: efforts.count, height: 12).transition(AnyTransition.pop)
                }
            },
        )
        .accessibilityIdentifier("\(identifier).effort")
    }

    private var contextRow: some View {
        let costsMore = contexts.first { $0.id == context }?.costsMore == true
        let label = { (id: String?) in id.map { id in contexts.first { $0.id == id }?.label ?? id } ?? String(localized: "Auto") }
        return ChoiceRow(
            title: String(localized: "Context window"),
            subtitle: Self.note(costsMore ? String(localized: "Costs more with this model.") : nil, waits: pending.context != nil),
            value: label(context), values: values(contexts.map(\.id), with: context), selection: context, label: label,
            choose: { choose(.context($0)) },
            leading: { IconTile(symbol: .chip, tint: TileTint.blue, size: 28) },
        )
        .accessibilityIdentifier("\(identifier).context")
    }

    /// What the agent has now always stands in the list. The system ticks the first entry of a menu without a chosen one.
    private func values(_ ids: [String], with current: String?) -> [String?] {
        let offered = (auto || current == nil ? [nil] : []) + ids
        return offered.contains(current) ? offered : offered + [current]
    }

    static func note(_ words: String? = nil, waits: Bool) -> String? {
        waits ? [String(localized: "After this turn"), words].compactMap(\.self).joined(separator: "\n") : words
    }
}
