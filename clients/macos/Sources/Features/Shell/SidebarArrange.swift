import KodosiBridge
import KodosiDesign
import SwiftUI
import UniformTypeIdentifiers

private let rowSpacing: CGFloat = 2

/// The session list with the two sections of the sidebar above it. A session stands in one place only.
struct SidebarListing {
    let unreads: [RuntimeSession]
    let pinned: [RuntimeSession]
    let computers: [SessionComputer]

    var ids: [String] {
        unreads.map(\.id) + pinned.map(\.id) + computers.flatMap(\.sessionIds)
    }
}

extension AppDependencies {
    var sidebarListing: SidebarListing {
        let unread = workbench.unreadSection
        let pins = workbench.pinnedSessionIds.filter { !unread.contains($0) }
        let listed = listedSessions
        return SidebarListing(
            unreads: listed.filter { unread.contains($0.id) },
            pinned: pins.compactMap { id in listed.first { $0.id == id } },
            computers: sessions.computers.keeping { !unread.contains($0) && !pins.contains($0) },
        )
    }
}

extension [RuntimeSession] {
    var unseenIds: [String] {
        compactMap { $0.unseen ? $0.id : nil }
    }
}

/// Where a row that the person drags would land in its list.
struct ListMove: Equatable {
    let id: String
    let place: Int

    static func landing(_ id: String, y: CGFloat, height: CGFloat, count: Int) -> ListMove? {
        guard height > 0, count > 1 else { return nil }
        let place = Int(y / (height + rowSpacing) * CGFloat(count))
        return ListMove(id: id, place: min(max(place, 0), count - 1))
    }

    func applied<Item: Identifiable<String>>(to items: [Item]) -> [Item] {
        guard let lifted = items.first(where: { $0.id == id }) else { return items }
        var arranged = items.filter { $0.id != id }
        arranged.insert(lifted, at: min(place, arranged.count))
        return arranged
    }

    /// Takes the drop, and says the new order when it is another one.
    func drop(_ type: UTType, _ info: DropInfo, in items: [some Identifiable<String>], arrange: ([String]) -> Void) {
        info.itemProviders(for: [type]).first?.loadDataRepresentation(forTypeIdentifier: type.identifier) { _, _ in }
        let arranged = applied(to: items).map(\.id)
        if arranged != items.map(\.id) { arrange(arranged) }
    }
}

private struct SessionRowStack<Row: View>: View {
    @Environment(\.theme) private var theme
    let sessions: [RuntimeSession]
    let move: ListMove?
    @ContentBuilder let row: (RuntimeSession) -> Row

    var body: some View {
        VStack(alignment: .leading, spacing: rowSpacing) {
            ForEach(move?.applied(to: sessions) ?? sessions) { session in
                let lifted = move?.id == session.id
                row(session)
                    .opacity(lifted ? 0 : 1)
                    .overlay { DropSlot(radius: Radius.md, shown: lifted) }
                    .transition(AnyTransition.rise)
            }
        }
        .animation(theme.motion.snappy, value: move)
    }
}

struct ArrangedRows<Row: View>: View {
    let sessions: [RuntimeSession]
    let arrange: ([String]) -> Void
    @ContentBuilder let row: (RuntimeSession) -> Row
    @State private var move: ListMove?
    @State private var height: CGFloat = 0

    var body: some View {
        SessionRowStack(sessions: sessions, move: move, row: row)
            .contentShape(Rectangle())
            .onGeometryChange(for: CGFloat.self, of: \.size.height) { height = $0 }
            .onDrop(of: [.kodosiSession], delegate: ArrangeDrop(sessions: sessions, height: height, move: $move, arrange: arrange))
    }
}

private struct ArrangeDrop: DropDelegate {
    let sessions: [RuntimeSession]
    let height: CGFloat
    @Binding var move: ListMove?
    let arrange: ([String]) -> Void

    private var dragged: String? {
        SessionDrag.current.flatMap { id in SessionDrag.fromSidebar && sessions.count > 1 && sessions.contains { $0.id == id } ? id : nil }
    }

    func validateDrop(info _: DropInfo) -> Bool {
        dragged != nil
    }

    func dropEntered(info: DropInfo) {
        follow(info)
    }

    func dropUpdated(info: DropInfo) -> DropProposal? {
        follow(info)
        return DropProposal(operation: .move)
    }

    func dropExited(info _: DropInfo) {
        move = nil
    }

    func performDrop(info: DropInfo) -> Bool {
        let target = move ?? landing(info)
        withTransaction(Transaction(animation: nil)) { move = nil }
        SessionDrag.end()
        target?.drop(.kodosiSession, info, in: sessions, arrange: arrange)
        return target != nil
    }

    private func follow(_ info: DropInfo) {
        guard let landing = landing(info), move != landing else { return }
        move = landing
    }

    private func landing(_ info: DropInfo) -> ListMove? {
        dragged.flatMap { ListMove.landing($0, y: info.location.y, height: height, count: sessions.count) }
    }
}

struct ArrangedFolders<Header: View, Row: View>: View {
    @Environment(\.theme) private var theme
    let computer: SessionComputer
    let collapsed: Set<String>
    let sessions: SessionStore
    @ContentBuilder let header: (SessionFolder, _ first: Bool) -> Header
    @ContentBuilder let row: (RuntimeSession) -> Row
    @State private var folderMove: ListMove?
    @State private var sessionMove: ListMove?
    @State private var heights: [String: CGFloat] = [:]
    @State private var rowFrames: [String: CGRect] = [:]

    var body: some View {
        let space = "sidebar.folders.\(computer.id)"
        let named = computer.folders.filter { $0.directory != nil }
        let shown = (folderMove?.applied(to: named) ?? named) + computer.folders.filter { $0.directory == nil }
        VStack(alignment: .leading, spacing: rowSpacing) {
            ForEach(shown) { group in
                let lifted = folderMove?.id == group.id
                let isCollapsed = group.directory != nil && collapsed.contains(group.id)
                let groupMove = sessionMove.flatMap { move in
                    group.sessionIds.contains(move.id) ? move : nil
                }
                VStack(alignment: .leading, spacing: rowSpacing) {
                    header(group, group.id == shown.first?.id)
                    if !isCollapsed {
                        SessionRowStack(sessions: sessions.sessions(group.sessionIds), move: groupMove, row: row)
                            .onGeometryChange(for: CGRect.self) { $0.frame(in: .named(space)) } action: { rowFrames[group.id] = $0 }
                            .transition(AnyTransition.rise)
                    }
                }
                .opacity(lifted ? 0 : 1)
                .overlay { DropSlot(radius: Radius.md, shown: lifted) }
                .onGeometryChange(for: CGFloat.self, of: \.size.height) { heights[group.id] = $0 }
            }
        }
        .coordinateSpace(.named(space))
        .contentShape(Rectangle())
        .onDrop(
            of: [.kodosiFolder, .kodosiSession],
            delegate: ArrangeFoldersDrop(
                computer: computer, namedFolders: named, collapsed: collapsed, sessions: sessions,
                heights: heights, rowFrames: rowFrames, folderMove: $folderMove, sessionMove: $sessionMove,
            ),
        )
        .animation(theme.motion.snappy, value: folderMove)
    }
}

private struct ArrangeFoldersDrop: DropDelegate {
    let computer: SessionComputer
    let namedFolders: [SessionFolder]
    let collapsed: Set<String>
    let sessions: SessionStore
    let heights: [String: CGFloat]
    let rowFrames: [String: CGRect]
    @Binding var folderMove: ListMove?
    @Binding var sessionMove: ListMove?

    private func draggedFolder(_ info: DropInfo) -> String? {
        guard info.hasItemsConforming(to: [.kodosiFolder]),
              FolderDrag.computerId == computer.id, namedFolders.count > 1,
              let id = FolderDrag.current, namedFolders.contains(where: { $0.id == id })
        else { return nil }
        return id
    }

    private func draggedSession(_ info: DropInfo) -> (id: String, folder: SessionFolder)? {
        guard info.hasItemsConforming(to: [.kodosiSession]),
              SessionDrag.fromSidebar, let id = SessionDrag.current,
              let folder = computer.folders.first(where: {
                  ($0.directory == nil || !collapsed.contains($0.id))
                      && $0.sessionIds.count > 1
                      && $0.sessionIds.contains(id)
              })
        else { return nil }
        return (id, folder)
    }

    func validateDrop(info: DropInfo) -> Bool {
        draggedFolder(info) != nil || draggedSession(info) != nil
    }

    func dropEntered(info: DropInfo) {
        follow(info)
    }

    func dropUpdated(info: DropInfo) -> DropProposal? {
        DropProposal(operation: follow(info) ? .move : .forbidden)
    }

    func dropExited(info _: DropInfo) {
        folderMove = nil
        sessionMove = nil
    }

    func performDrop(info: DropInfo) -> Bool {
        let folder = draggedFolder(info).map { folderMove ?? folderLanding(info, dragged: $0) }
        let session = folder == nil ? draggedSession(info) : nil
        let landing = session.flatMap { sessionMove ?? sessionLanding(info, dragged: $0) }
        withTransaction(Transaction(animation: nil)) {
            folderMove = nil
            sessionMove = nil
        }
        FolderDrag.end()
        SessionDrag.end()
        folder?.drop(.kodosiFolder, info, in: namedFolders) { sessions.arrange(folders: $0) }
        if let session {
            landing?.drop(.kodosiSession, info, in: sessions.sessions(session.folder.sessionIds)) {
                sessions.arrange($0, in: session.folder)
            }
        }
        return folder != nil || landing != nil
    }

    @discardableResult
    private func follow(_ info: DropInfo) -> Bool {
        if let dragged = draggedFolder(info) {
            let landing = folderLanding(info, dragged: dragged)
            if folderMove != landing {
                folderMove = landing
            }
            return true
        }
        if let dragged = draggedSession(info), let landing = sessionLanding(info, dragged: dragged) {
            if sessionMove != landing {
                sessionMove = landing
            }
            return true
        }
        if folderMove != nil || sessionMove != nil {
            folderMove = nil
            sessionMove = nil
        }
        return false
    }

    private func folderLanding(_ info: DropInfo, dragged: String) -> ListMove {
        let others = namedFolders.filter { $0.id != dragged }
        var y: CGFloat = 0
        for (index, folder) in others.enumerated() {
            let h = max(heights[folder.id] ?? 32, 24)
            if info.location.y < y + h / 2 {
                return ListMove(id: dragged, place: index)
            }
            y += h + rowSpacing
        }
        return ListMove(id: dragged, place: others.count)
    }

    private func sessionLanding(_ info: DropInfo, dragged: (id: String, folder: SessionFolder)) -> ListMove? {
        guard let frame = rowFrames[dragged.folder.id],
              info.location.y >= frame.minY - 32, info.location.y <= frame.maxY + 24
        else { return nil }
        return ListMove.landing(dragged.id, y: min(max(info.location.y - frame.minY, 0), frame.height), height: frame.height,
                                count: dragged.folder.sessionIds.count)
    }
}
