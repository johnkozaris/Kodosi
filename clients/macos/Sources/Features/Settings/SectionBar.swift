import KodosiDesign
import SwiftUI

/// The sections of Settings. Each keeps its picture and its word in a place that does not move, and the
/// chosen one rises. Where the words do not fit side by side, the bar takes two rows.
struct SectionBar: View {
    @Environment(\.theme) private var theme
    @Namespace private var thumb
    @Binding var selection: WorkbenchState.SettingsSection

    var body: some View {
        EqualCells {
            ForEach(WorkbenchState.SettingsSection.allCases, id: \.self) { section in
                let selected = section == selection
                Button { selection = section } label: {
                    VStack(spacing: 6) {
                        Image(icon: selected ? section.symbol.fill : section.symbol).font(scaled: 15, weight: .semibold)
                            .foregroundStyle(selected ? theme.colors.accentStrong : theme.colors.inkMuted)
                        Text(section.title).appTextStyle(.caption).fontWeight(.medium).lineLimit(1)
                            .foregroundStyle(selected ? theme.colors.ink : theme.colors.inkMuted)
                    }
                    .padding(.horizontal, 4)
                    .frame(maxWidth: .infinity, minHeight: 50)
                    .background {
                        if selected {
                            RaisedBackground(shape: RoundedRectangle(cornerRadius: Radius.tile, style: .continuous),
                                             fill: theme.colors.raised, elevation: .resting)
                                .matchedGeometryEffect(id: "thumb", in: thumb)
                        }
                    }
                    .touchTarget(RoundedRectangle(cornerRadius: Radius.tile, style: .continuous))
                }
                .buttonStyle(.plain)
                .help(section.title)
                .accessibilityAddTraits(selected ? .isSelected : [])
                .accessibilityIdentifier("settings.\(section.rawValue)")
            }
        }
        .padding(3)
        .well(Radius.tile + 3)
        .animation(theme.motion.snappy, value: selection)
    }
}

/// Lays its views out in cells of one size: side by side when they fit, else in two rows.
private struct EqualCells: Layout {
    private static let gap: CGFloat = 2

    private func cell(_ subviews: Subviews) -> CGSize {
        subviews.map { $0.sizeThatFits(.unspecified) }.reduce(.zero) { CGSize(width: max($0.width, $1.width), height: max($0.height, $1.height)) }
    }

    private func columns(_ subviews: Subviews, cell: CGSize, width: CGFloat?) -> Int {
        let count = subviews.count
        guard let width, CGFloat(count) * cell.width + CGFloat(count - 1) * Self.gap > width else { return max(1, count) }
        return (count + 1) / 2
    }

    func sizeThatFits(proposal: ProposedViewSize, subviews: Subviews, cache _: inout ()) -> CGSize {
        let cell = cell(subviews)
        let columns = columns(subviews, cell: cell, width: proposal.width)
        let rows = (subviews.count + columns - 1) / columns
        return CGSize(width: proposal.width ?? CGFloat(columns) * cell.width + CGFloat(columns - 1) * Self.gap,
                      height: CGFloat(rows) * cell.height + CGFloat(max(0, rows - 1)) * Self.gap)
    }

    func placeSubviews(in bounds: CGRect, proposal _: ProposedViewSize, subviews: Subviews, cache _: inout ()) {
        let cell = cell(subviews)
        let columns = columns(subviews, cell: cell, width: bounds.width)
        let width = (bounds.width - CGFloat(columns - 1) * Self.gap) / CGFloat(columns)
        for (index, subview) in subviews.enumerated() {
            subview.place(at: CGPoint(x: bounds.minX + CGFloat(index % columns) * (width + Self.gap),
                                      y: bounds.minY + CGFloat(index / columns) * (cell.height + Self.gap)),
                          proposal: ProposedViewSize(width: width, height: cell.height))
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
