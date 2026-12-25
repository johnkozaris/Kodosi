import KodosiBridge
import KodosiDesign
import SwiftUI

enum SidebarIndent {
    static let header: CGFloat = 8
}

private struct SidebarHeaderActions<Content: View>: View {
    @ContentBuilder let content: () -> Content

    var body: some View {
        HStack(spacing: 2, content: content)
            .padding(.leading, 14)
            .background {
                LinearGradient(
                    stops: [.init(color: .clear, location: 0), .init(color: .black, location: 0.28)],
                    startPoint: .leading, endPoint: .trailing,
                )
                .blendMode(.destinationOut)
                .allowsHitTesting(false)
            }
            .transition(.opacity)
    }
}

struct SidebarPinnedHeader: View {
    @Environment(\.theme) private var theme

    var body: some View {
        HStack(spacing: 6) {
            Image(icon: .pin.fill).font(scaled: 9, weight: .semibold)
                .foregroundStyle(theme.colors.inkFaint).frame(width: 13)
            Text("Pinned").appTextStyle(.caption).foregroundStyle(theme.colors.inkFaint)
            Spacer(minLength: 0)
        }
        .padding(.leading, SidebarIndent.header).frame(height: 24).padding(.top, 6)
        .accessibilityElement(children: .combine).accessibilityAddTraits(.isHeader)
        .accessibilityIdentifier("sidebar.pinned")
    }
}

struct SidebarComputerHeader: View {
    @Environment(AppDependencies.self) private var deps
    @Environment(\.theme) private var theme
    @State private var hovered = false
    @FocusState private var focused: Bool
    let computer: SessionComputer
    let collapsed: Bool
    let first: Bool
    let toggle: () -> Void

    private var machine: ComputerPower? {
        guard computer.owner == nil else { return nil }
        return deps.power.computer(of: computer.deviceId)
    }

    private var title: String {
        computer.title ?? ThisDevice.title
    }

    var body: some View {
        let target = hovered || focused ? machine : nil
        let identifier = "sidebar.computer.\(AccessibilityIdentifier.token(computer.id))"
        Button(action: toggle) {
            HStack(spacing: 6) {
                ComputerCaption(title: title, system: deps.hostSystem(computer.deviceId), ownerName: computer.owner?.name,
                                ownerKey: computer.owner?.userId, away: computer.away, size: 14, style: .footnote)
                    .truncationMode(.middle)
                    .fontWeight(.semibold)
                FoldTriangle(collapsed: collapsed)
                Spacer(minLength: 4)
                if collapsed {
                    SessionFoldMarks(ids: computer.sessionIds)
                        .opacity(target == nil ? 1 : 0)
                }
            }
            .foregroundStyle(hovered ? theme.colors.ink : theme.colors.inkMuted)
            .padding(.leading, SidebarIndent.header).padding(.trailing, 4).frame(height: 26).contentShape(Rectangle())
        }
        .buttonStyle(.plain)
        .help(help)
        .accessibilityLabel(Text(help)).accessibilityAddTraits(.isHeader)
        .accessibilityValue(Text(collapsed ? "Collapsed" : "Expanded"))
        .accessibilityIdentifier(identifier)
        .contextMenu {
            if let machine {
                Button("Machine settings") { deps.workbench.showMachines(machine.deviceId) }
            }
        }
        .overlay(alignment: .trailing) {
            if let target {
                SidebarHeaderActions {
                    if target.away == .asleep, target.canWake {
                        IconButton(title: "Wake", symbol: .alarm, identifier: "\(identifier).wake", size: 20) {
                            deps.power.wake(target.deviceId)
                        }
                    }
                    IconButton(title: "Machine settings", symbol: .settings, identifier: "\(identifier).settings", size: 20) {
                        deps.workbench.showMachines(target.deviceId)
                    }
                }
            }
        }
        .compositingGroup()
        .contentShape(Rectangle())
        .focused($focused)
        .onHover { hovered = $0 }
        .animation(theme.motion.hover, value: hovered)
        .padding(.top, first ? 0 : 16)
    }

    private var help: String {
        guard let name = computer.name else { return title }
        let place = computer.owner.map { String(localized: "\($0.name)'s \(name)") } ?? name
        return computer.away ? String(localized: "\(place) is offline") : place
    }
}

struct SidebarFolderHeader: View {
    @Environment(AppDependencies.self) private var deps
    @Environment(\.theme) private var theme
    @State private var hovered = false
    @State private var branching = false
    @State private var choosingOffline = false
    let computer: SessionComputer
    let folder: SessionFolder
    let directory: String
    let collapsed: Bool
    let underCaption: Bool
    let toggle: () -> Void

    private var branches: Bool {
        computer.deviceId == nil && folder.repository
    }

    private func start(like: String?) {
        deps.openSession(SessionStart(directory: directory, computer: computer.deviceId, like: like))
    }

    var body: some View {
        let identifier = "sidebar.folder.\(AccessibilityIdentifier.token(folder.id))"
        let showingActions = (computer.away && (hovered || choosingOffline)) || (computer.canStart && (hovered || branching))
        Button(action: toggle) {
            HStack(spacing: 6) {
                Image(icon: .folder.fill)
                    .font(scaled: 10, weight: .medium).foregroundStyle(theme.colors.inkFaint).frame(width: 13)
                Text(folder.name ?? directory)
                    .appTextStyle(.caption).foregroundStyle(hovered ? theme.colors.inkMuted : theme.colors.inkFaint)
                    .lineLimit(1).layoutPriority(1)
                FoldTriangle(collapsed: collapsed)
                Spacer(minLength: 4)
                if collapsed {
                    SessionFoldMarks(ids: folder.sessionIds)
                        .opacity(showingActions ? 0 : 1)
                }
            }
            .padding(.leading, SidebarIndent.header).padding(.trailing, 4).frame(height: 24).contentShape(Rectangle())
        }
        .buttonStyle(.plain).help(directory)
        .accessibilityValue(Text(collapsed ? "Collapsed" : "Expanded"))
        .accessibilityIdentifier(identifier)
        .contextMenu {
            if computer.canStart {
                if let like = folder.like {
                    OneSession(like) { session in
                        Button("New \(session.agent.label) here") { start(like: like) }
                    }
                }
                Button("New session here") { start(like: nil) }
                if branches {
                    Button("New session on a new branch…") { branching = true }
                }
            }
            if computer.away {
                Button("Close sessions", role: .destructive) { choosingOffline = true }
            }
        }
        .overlay(alignment: .trailing) {
            if showingActions {
                SidebarHeaderActions {
                    if computer.away, hovered || choosingOffline {
                        IconButton(title: "Close sessions", symbol: .close, identifier: "\(identifier).close", size: 20, destructive: true) {
                            choosingOffline = true
                        }
                    }
                    if computer.canStart {
                        if branches, hovered || branching {
                            IconButton(title: "New session on a new branch", symbol: .branch, identifier: "\(identifier).branch", size: 20,
                                       open: branching)
                            {
                                branching = true
                            }
                            .kodosiPopover(isPresented: $branching, arrowEdge: .trailing) { NewBranchPopover(directory: directory) }
                        }
                        if hovered {
                            let agent = folder.like.flatMap(deps.session)?.agent.label
                            IconButton(title: agent.map { "New \($0) here" } ?? "New session here", symbol: .add, identifier: "\(identifier).new",
                                       size: 20)
                            {
                                start(like: folder.like)
                            }
                        }
                    }
                }
            }
        }
        .compositingGroup()
        .padding(.top, underCaption ? 1 : 8)
        .contentShape(Rectangle())
        .onHover { hovered = $0 }
        .animation(theme.motion.hover, value: hovered)
        .offlineChoice($choosingOffline, for: folder.sessionIds)
    }
}

struct SidebarSectionHeader<Trail: View, Accessory: View>: View {
    @Environment(\.theme) private var theme
    @State private var hovered = false
    let title: LocalizedStringKey
    let identifier: String
    var collapsed: Bool?
    let open: (() -> Void)?
    @ContentBuilder let trail: () -> Trail
    @ContentBuilder let accessory: () -> Accessory

    var body: some View {
        HStack(spacing: 4) {
            if let open {
                Button(action: open) { label }
                    .buttonStyle(.plain)
                    .onHover { hovered = $0 }
                    .onDisappear { hovered = false }
                    .animation(theme.motion.hover, value: hovered)
                    .accessibilityAddTraits(.isHeader)
                    .accessibilityValue(collapsed.map { Text($0 ? "Collapsed" : "Expanded") } ?? Text(verbatim: ""))
                    .accessibilityIdentifier(identifier)
            } else {
                label
                    .accessibilityAddTraits(.isHeader)
                    .accessibilityIdentifier(identifier)
            }
            accessory()
        }
    }

    private var label: some View {
        HStack(spacing: 6) {
            Text(title).appTextStyle(.footnote).fontWeight(.semibold)
                .foregroundStyle(open != nil && hovered ? theme.colors.ink : theme.colors.inkMuted)
            if let collapsed {
                FoldTriangle(collapsed: collapsed)
            }
            Spacer(minLength: 4)
            trail()
        }
        .padding(.leading, SidebarIndent.header).frame(height: 26).contentShape(Rectangle())
    }
}

extension SidebarSectionHeader where Trail == EmptyView, Accessory == EmptyView {
    init(title: LocalizedStringKey, identifier: String, open: (() -> Void)? = nil) {
        self.init(title: title, identifier: identifier, open: open, trail: { EmptyView() }, accessory: { EmptyView() })
    }
}
