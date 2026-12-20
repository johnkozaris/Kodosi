import KodosiDesign
import SwiftUI

/// The sections of Settings in one line: each with its picture beside its word, the chosen one raised.
/// Where the line does not fit, the bar takes two rows.
struct SectionBar: View {
    @Environment(\.theme) private var theme
    @Namespace private var thumb
    @Binding var selection: WorkbenchState.SettingsSection

    var body: some View {
        SectionCells {
            ForEach(WorkbenchState.SettingsSection.allCases, id: \.self) { section in
                let selected = section == selection
                Button { selection = section } label: {
                    HStack(spacing: 4) {
                        Image(icon: selected ? section.symbol.fill : section.symbol).font(scaled: 11, weight: .semibold)
                            .foregroundStyle(selected ? theme.colors.accentStrong : theme.colors.inkMuted)
                        Text(section.title).lineLimit(1)
                            .foregroundStyle(selected ? theme.colors.ink : theme.colors.inkMuted)
                    }
                    .appTextStyle(.caption).fontWeight(.medium)
                    .padding(.horizontal, 8)
                    .frame(maxWidth: .infinity)
                    .controlHeight(24)
                    .background {
                        if selected {
                            RaisedBackground(shape: Capsule(), fill: theme.colors.raised, elevation: .resting)
                                .matchedGeometryEffect(id: "thumb", in: thumb)
                        }
                    }
                    .touchTarget(Capsule())
                }
                .buttonStyle(.plain)
                .help(section.title)
                .accessibilityAddTraits(selected ? .isSelected : [])
                .accessibilityIdentifier("settings.\(section.rawValue)")
            }
        }
        .padding(2)
        .well(14)
        .animation(theme.motion.snappy, value: selection)
    }
}

/// Lays the sections out in one line at the width of their words. Where that does not fit, in two rows of cells of one size.
private struct SectionCells: Layout {
    private static let gap: CGFloat = 2

    private struct Plan {
        let sizes: [CGSize]
        /// The cells of a row, or nil while all stand in one line.
        let columns: Int?

        var height: CGFloat {
            sizes.map(\.height).max() ?? 0
        }
    }

    private func plan(_ subviews: Subviews, width: CGFloat?) -> Plan {
        let sizes = subviews.map { $0.sizeThatFits(.unspecified) }
        let line = sizes.reduce(0) { $0 + $1.width } + CGFloat(max(0, sizes.count - 1)) * Self.gap
        guard let width, line > width else { return Plan(sizes: sizes, columns: nil) }
        return Plan(sizes: sizes, columns: (sizes.count + 1) / 2)
    }

    func sizeThatFits(proposal: ProposedViewSize, subviews: Subviews, cache _: inout ()) -> CGSize {
        let plan = plan(subviews, width: proposal.width)
        guard let columns = plan.columns, let width = proposal.width else {
            return CGSize(width: plan.sizes.reduce(0) { $0 + $1.width } + CGFloat(max(0, plan.sizes.count - 1)) * Self.gap,
                          height: plan.height)
        }
        let rows = (plan.sizes.count + columns - 1) / columns
        return CGSize(width: width, height: CGFloat(rows) * plan.height + CGFloat(rows - 1) * Self.gap)
    }

    func placeSubviews(in bounds: CGRect, proposal _: ProposedViewSize, subviews: Subviews, cache _: inout ()) {
        let plan = plan(subviews, width: bounds.width)
        guard let columns = plan.columns else {
            var x = bounds.minX
            for (subview, size) in zip(subviews, plan.sizes) {
                subview.place(at: CGPoint(x: x, y: bounds.minY), proposal: ProposedViewSize(width: size.width, height: plan.height))
                x += size.width + Self.gap
            }
            return
        }
        let width = (bounds.width - CGFloat(columns - 1) * Self.gap) / CGFloat(columns)
        for (index, subview) in subviews.enumerated() {
            subview.place(at: CGPoint(x: bounds.minX + CGFloat(index % columns) * (width + Self.gap),
                                      y: bounds.minY + CGFloat(index / columns) * (plan.height + Self.gap)),
                          proposal: ProposedViewSize(width: width, height: plan.height))
        }
    }
}

extension WorkbenchState.SettingsSection {
    var title: String {
        switch self {
        case .general: String(localized: "General")
        case .terminal: String(localized: "Terminal")
        case .agents: String(localized: "Agents")
        case .dosi: String(localized: "Dosi")
        case .browser: String(localized: "Browser")
        case .documents: String(localized: "Documents")
        case .account: String(localized: "Account")
        case .shortcuts: String(localized: "Shortcuts")
        }
    }

    var symbol: KodosiIcon {
        switch self {
        case .general: .settings
        case .terminal: .terminal
        case .agents: .agents
        case .dosi: .dosi
        case .browser: .browserA
        case .documents: .liveDoc
        case .account: .person
        case .shortcuts: .command
        }
    }
}
