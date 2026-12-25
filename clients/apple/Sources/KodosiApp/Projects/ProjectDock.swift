import KodosiBridge
import KodosiDesign
import SwiftUI

/// The row that changes between the parts of a project.
public struct ProjectDock: View {
    #if os(iOS)
        private static let height: CGFloat = 34
        private static let padding: CGFloat = 14
    #else
        private static let height: CGFloat = 28
        private static let padding: CGFloat = 11
    #endif

    private struct Key: Identifiable {
        let id: ProjectPart
        let title: String
        let symbol: KodosiIcon
        let count: Int
        var progress: Double?
    }

    @Environment(ProjectStore.self) private var projects
    @Environment(SessionStore.self) private var sessions
    @Environment(\.theme) private var theme
    @Namespace private var thumb
    private let projectId: String
    private let parts: [ProjectPart]
    private let selection: ProjectPart
    private let named: Bool
    private let select: (ProjectPart) -> Void

    /// With `named` every part shows its name. Without it only the chosen one does, for a screen as narrow as a phone's.
    public init(
        projectId: String, parts: [ProjectPart], selection: ProjectPart, named: Bool = false,
        select: @escaping (ProjectPart) -> Void,
    ) {
        self.projectId = projectId
        self.parts = parts
        self.selection = selection
        self.named = named
        self.select = select
    }

    public var body: some View {
        let keys = parts.map(key), fresh = projects.view(projectId).fresh
        HStack(spacing: 2) {
            ForEach(keys) { key in
                let selected = key.id == selection, fresh = fresh.contains(key.id)
                Button {
                    select(key.id)
                } label: {
                    HStack(spacing: 6) {
                        glyph(key, selected: selected).hop(when: fresh)
                        if selected || named {
                            Text(key.title).fixedSize()
                                .transition(.opacity.combined(with: .offset(x: -6)))
                        }
                        if key.count > 0, named || !selected {
                            Text(key.count, format: .number).monospacedDigit()
                                .foregroundStyle(theme.colors.inkFaint)
                        }
                    }
                    .appTextStyle(.footnote)
                    .fontWeight(.medium)
                    .foregroundStyle(selected ? theme.colors.ink : theme.colors.inkMuted)
                    .padding(.horizontal, Self.padding)
                    .controlHeight(Self.height)
                    .background {
                        if selected {
                            RaisedBackground(shape: Capsule(), fill: theme.colors.raised, elevation: .resting)
                                .matchedGeometryEffect(id: "thumb", in: thumb)
                        }
                    }
                    .clipShape(Capsule())
                    .overlay(alignment: .topTrailing) {
                        if fresh, !selected {
                            BreathingDot(color: theme.colors.glowOrange, size: 6).offset(x: -3, y: 3)
                                .transition(AnyTransition.pop)
                        }
                    }
                    .touchTarget(Capsule())
                }
                .buttonStyle(.plain)
                .help(named ? "" : key.title)
                .accessibilityLabel(Text(key.title))
                .accessibilityValue(key.count > 0 ? Text(key.count, format: .number) : Text(verbatim: ""))
                .accessibilityAddTraits(selected ? .isSelected : [])
                .accessibilityIdentifier("project.part.\(key.id)")
            }
        }
        .padding(3)
        .wellCapsule()
        .animation(theme.motion.snappy, value: selection)
        .animation(theme.motion.snappy, value: keys.map(\.count))
    }

    private func key(_ part: ProjectPart) -> Key {
        let snapshot = projects.snapshots[projectId]
        switch part {
        case .sessions:
            return Key(id: part, title: String(localized: "Sessions"), symbol: .terminal,
                       count: sessions.ofProject[projectId]?.count ?? 0)
        case .conversation:
            return Key(id: part, title: String(localized: "Chat"), symbol: .chats, count: projects.newMessages(in: projectId))
        case .tasks:
            let tasks = snapshot?.tasks ?? [], open = tasks.count { !$0.closed }
            return Key(id: part, title: String(localized: "Tasks"), symbol: .tasks, count: open,
                       progress: tasks.isEmpty ? nil : Double(tasks.count - open) / Double(tasks.count))
        case .repositories:
            return Key(id: part, title: String(localized: "Repositories"), symbol: .repository,
                       count: snapshot?.repositories.count ?? 0)
        }
    }

    @ContentBuilder
    private func glyph(_ key: Key, selected: Bool) -> some View {
        if let progress = key.progress {
            ProgressRing(value: progress, size: 14, lineWidth: 2.4)
        } else {
            Image(icon: selected ? key.symbol.fill : key.symbol).font(scaled: 12, weight: .semibold)
                .foregroundStyle(selected ? theme.colors.accentStrong : theme.colors.inkMuted)
        }
    }
}
