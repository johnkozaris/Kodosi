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
        .points($hovered, at: option.id)
        .accessibilityLabel(Text(verbatim: option.label))
        .accessibilityHint(Text(verbatim: option.detail))
        .accessibilityAddTraits(selected ? [.isButton, .isSelected] : .isButton)
        .accessibilityIdentifier("\(identifier).\(AccessibilityIdentifier.token(option.id))")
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
