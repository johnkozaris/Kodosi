import KodosiBridge
import KodosiDesign
import SwiftUI

struct SessionsHome: View {
    @Environment(AppModel.self) private var model
    @Environment(\.theme) private var theme
    @Environment(\.openRoute) private var openRoute
    @State private var query = ""
    @State private var prompt: SessionPrompt?
    @State private var newSession: NewSession?

    private var store: SessionStore {
        model.sessions
    }

    var body: some View {
        let words = query.trimmingCharacters(in: .whitespacesAndNewlines)
        let computers = words.isEmpty ? store.computers : store.computers.keeping { store.session($0)?.matches(words) == true }
        // Without a connection nothing comes that would be worth the wait.
        let listed = store.listed || !model.account.online
        let placeholder = Placeholder(isEmpty: computers.isEmpty, listed: listed, searching: !words.isEmpty)
        List {
            ForEach(computers) { computer in
                let power = computer.owner == nil ? model.power[computer.id] : nil
                ComputerHeader(computer: computer, newSession: starting(on: computer), power: power,
                               open: power.map { power in { openRoute(ComputerRoute(deviceId: power.deviceId)) } })
                {
                    model.power.wake(computer.id)
                }
                .cardRow(top: computer.id == computers.first?.id ? 4 : 18, bottom: 0)
                ForEach(computer.folders) { folder in
                    if let directory = folder.directory {
                        FolderHeader(id: folder.id, name: folder.name ?? directory, newSession: starting(on: computer, in: directory))
                            .cardRow(top: folder.id == computer.folders.first?.id ? 0 : 6, bottom: 0, indent: Self.folderIndent)
                    }
                    ForEach(folder.sessionIds, id: \.self) { id in
                        OneSession(id) { row($0) }
                            .cardRow(indent: folder.directory == nil ? 0 : Self.folderIndent)
                    }
                }
            }
        }
        .listStyle(.plain)
        .environment(\.defaultMinListRowHeight, 0)
        .scrollContentBackground(.hidden)
        .background(theme.colors.surface)
        .readableWidth()
        .refreshable { await store.refresh() }
        .overlay {
            emptyContent(placeholder)
                .animation(theme.motion.fade, value: placeholder)
        }
        .tabPage("Sessions")
        .toolbar {
            ToolbarItem(placement: .primaryAction) {
                IconButton(title: "New session", symbol: .add, identifier: "terminals.new", size: 32) {
                    newSession = NewSession(model)
                }
            }
            .sharedBackgroundVisibility(.hidden)
        }
        .pageSearch($query, prompt: Text("Search sessions"))
        .navigationDestination(for: SessionRoute.self) { route in
            SessionScreen(sessionId: route.sessionId)
        }
        .navigationDestination(for: ComputerRoute.self) { route in
            ComputerDetailView(deviceId: route.deviceId)
        }
        .sessionPrompts($prompt)
        .newSessionSheet($newSession)
        .modifier(SessionsFeedback(store: store))
        .accessibilityIdentifier("terminals.home")
        .safeAreaInset(edge: .top, spacing: 0) {
            if !model.shares.items.isEmpty {
                PendingSharesButton()
            }
        }
    }

    private static let folderIndent: CGFloat = 8

    private func starting(on computer: SessionComputer, in folder: String? = nil) -> (() -> Void)? {
        computer.canStart ? { newSession = NewSession(model, computer: computer.id, folder: folder) } : nil
    }

    private func row(_ session: RuntimeSession) -> some View {
        let identifier = "terminals.row.\(AccessibilityIdentifier.token(session.id))"
        return SessionListCard(
            session: session, sign: session.sign, viewers: model.viewers(of: session), showsOwner: false, showsFolder: false,
        ) {
            openRoute(SessionRoute(sessionId: session.id))
        }
        .swipeKeys(edge: .leading) {
            if session.isOwner {
                Button("Rename", icon: .edit) { prompt = .rename(session) }
                    .tint(TileTint.graphite)
                    .accessibilityIdentifier("\(identifier).rename")
            }
        }
        .swipeKeys(edge: .trailing, allowsFullSwipe: false) {
            if session.isOwner {
                Button("Close", icon: .close, role: .destructive) { prompt = .closing(session) }
                    .tint(theme.colors.danger)
                    .disabled(!session.canClose)
                    .accessibilityIdentifier("\(identifier).close")
            } else if session.canLeave {
                Button("Leave", icon: .leave, role: .destructive) { prompt = .leave(session) }
                    .tint(theme.colors.danger)
                    .accessibilityIdentifier("\(identifier).leave")
            }
        }
        .contextMenu { actions(for: session) }
        .accessibilityIdentifier(identifier)
    }

    @ContentBuilder
    private func actions(for session: RuntimeSession) -> some View {
        if session.unseen {
            Button("Mark as read", icon: .answered) { store.markUnread(session, false) }
        } else {
            Button("Mark as unread", icon: .appBadge) { store.markUnread(session, true) }
        }
        if session.isOwner {
            Button("Rename", icon: .edit) { prompt = .rename(session) }
        }
        if session.canControl {
            Button("Interrupt", icon: .stop.fill) { store.interrupt(session) }
        }
        SessionEndKeys(session: session, prompt: $prompt)
    }

    private enum Placeholder: Equatable {
        case loading, nothingMatches, noTerminals

        init?(isEmpty: Bool, listed: Bool, searching: Bool) {
            guard isEmpty else { return nil }
            self = !listed ? .loading : searching ? .nothingMatches : .noTerminals
        }
    }

    private func emptyContent(_ placeholder: Placeholder?) -> some View {
        ZStack {
            switch placeholder {
            case .loading:
                SessionsLoading()
                    .transition(.opacity)
            case .nothingMatches:
                NothingMatches()
                    .transition(.opacity)
            case .noTerminals:
                SessionsEmpty()
                    .transition(.opacity)
            case nil:
                EmptyView()
            }
        }
    }
}

/// The phone taps when a session calls, and again when one is done.
private struct SessionsFeedback: ViewModifier {
    let store: SessionStore

    func body(content: Content) -> some View {
        content
            .sensoryFeedback(.impact(weight: .medium), trigger: ids(where: \.needsYou), condition: arrived)
            .sensoryFeedback(.success, trigger: ids { $0.waiting == .done && $0.attention }, condition: arrived)
    }

    private func ids(where holds: (RuntimeSession) -> Bool) -> [String]? {
        store.listed ? store.entries.filter(holds).map(\.id) : nil
    }

    private func arrived(_ old: [String]?, _ new: [String]?) -> Bool {
        guard let old, let new else { return false }
        return !Set(new).subtracting(old).isEmpty
    }
}

private struct ComputerHeader: View {
    @Environment(\.theme) private var theme
    let computer: SessionComputer
    let newSession: (() -> Void)?
    let power: ComputerPower?
    let open: (() -> Void)?
    let wake: () -> Void

    private var title: String {
        computer.title ?? ""
    }

    var body: some View {
        let token = AccessibilityIdentifier.token(computer.id)
        HStack(spacing: 7) {
            Group {
                if let open {
                    Button(action: open) { caption.contentShape(Rectangle()) }
                        .buttonStyle(PressScaleStyle(scale: 0.97))
                } else {
                    caption
                }
            }
            .accessibilityElement(children: .combine)
            .accessibilityAddTraits(.isHeader)
            .accessibilityIdentifier("terminals.computer.\(token)")
            Spacer(minLength: 0)
            if power?.busy == .waking {
                Text("Waking…").appTextStyle(.caption)
                    .accessibilityIdentifier("terminals.group.waking.\(token)")
            } else if power?.canWake == true {
                Button("Wake", action: wake)
                    .buttonStyle(.kodosi(.ghost, size: .small))
                    .accessibilityLabel(Text("Wake \(title)"))
                    .accessibilityIdentifier("terminals.group.wake.\(token)")
            }
            if let newSession {
                IconButton(title: "New session", symbol: .add, identifier: "terminals.group.new.\(token)", size: 28, action: newSession)
                    .accessibilityValue(Text(verbatim: title))
            }
        }
        .foregroundStyle(theme.colors.inkMuted)
        .frame(minHeight: 44)
    }

    private var caption: some View {
        HStack(spacing: 7) {
            ComputerCaption(title: title, system: power?.system, ownerName: computer.owner?.name, ownerKey: computer.owner?.userId,
                            away: computer.away, size: 18, style: .subhead)
            Text(computer.sessionIds.count, format: .number)
                .appTextStyle(.caption)
                .monospacedDigit()
                .foregroundStyle(theme.colors.inkFaint)
                .fixedSize()
            if open != nil {
                Image(icon: .chevronRight)
                    .font(scaled: 10, weight: .semibold)
                    .foregroundStyle(theme.colors.inkFaint)
            }
        }
    }
}

private struct FolderHeader: View {
    @Environment(\.theme) private var theme
    let id: String
    let name: String
    let newSession: (() -> Void)?

    var body: some View {
        HStack(spacing: 6) {
            Image(icon: .folder.fill)
                .font(.footnote.weight(.semibold))
                .foregroundStyle(theme.colors.inkFaint)
            Text(name)
                .appTextStyle(.footnote)
                .fontWeight(.medium)
                .foregroundStyle(theme.colors.inkMuted)
                .lineLimit(1)
            Spacer(minLength: 0)
        }
        .frame(minHeight: 30)
        .contentShape(Rectangle())
        .contextMenu {
            if let newSession {
                Button("New session here", icon: .add, action: newSession)
            }
        }
        .accessibilityElement(children: .combine)
        .accessibilityAddTraits(.isHeader)
        .accessibilityActions {
            if let newSession {
                Button("New session here", action: newSession)
            }
        }
        .accessibilityIdentifier("terminals.folder.\(AccessibilityIdentifier.token(id))")
    }
}

struct NothingMatches: View {
    @Environment(\.theme) private var theme

    var body: some View {
        Text("Nothing matches.")
            .appTextStyle(.footnote)
            .foregroundStyle(theme.colors.inkMuted)
            .frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .top)
            .padding(.top, 40)
    }
}

/// In a list the system sets an icon and its words apart, as in its own rows. In a card and its keys they stand together.
private struct CardLabelStyle: LabelStyle {
    func makeBody(configuration: Configuration) -> some View {
        HStack(spacing: 8) {
            configuration.icon
            configuration.title
        }
    }
}

extension View {
    func cardRow(top: CGFloat = 5, bottom: CGFloat = 5, indent: CGFloat = 0) -> some View {
        labelStyle(CardLabelStyle())
            .listRowInsets(EdgeInsets(top: top, leading: 16 + indent, bottom: bottom, trailing: 16))
            .listRowSeparator(.hidden)
            .listRowBackground(Color.clear)
    }
}
