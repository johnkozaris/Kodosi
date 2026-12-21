import KodosiBridge
import SwiftUI

struct ChangedFileEntry: Identifiable, Equatable {
    let id: String
    let path: String
    let displayPath: String
    let added: Int
    let removed: Int
    let lines: [ChangeLine]

    var topDirectory: String {
        let trimmed = displayPath.hasPrefix("/") ? String(displayPath.dropFirst()) : displayPath
        guard let slash = trimmed.firstIndex(of: "/") else { return "" }
        return String(trimmed[...slash])
    }

    var parentPath: String {
        guard let slash = displayPath.lastIndex(of: "/") else { return "" }
        return String(displayPath[...slash])
    }

    var fileName: String {
        HostPath.folderName(displayPath)
    }

    static let maxShownLines = 40

    static func files(in items: [ChatItem]) -> [ChangedFileEntry] {
        var order: [String] = []
        var byPath: [String: ChangedFileEntry] = [:]
        for item in items {
            guard case let .tool(tool) = item.body, tool.state == .done, case let .change(files)? = tool.detail else { continue }
            for (offset, file) in files.enumerated() {
                let earlier = byPath[file.path]
                if earlier == nil { order.append(file.path) }
                let lines = earlier?.lines ?? []
                byPath[file.path] = ChangedFileEntry(
                    id: earlier?.id ?? (files.count == 1 ? item.id : "\(item.id).\(offset)"),
                    path: file.path, displayPath: file.display ?? file.path,
                    added: (earlier?.added ?? 0) + file.added,
                    removed: (earlier?.removed ?? 0) + file.removed,
                    lines: lines + file.lines.prefix(maxShownLines - lines.count),
                )
            }
        }
        return order.compactMap { byPath[$0] }
    }
}

struct ChatFileBatchLine: View {
    @Environment(\.theme) private var theme
    let files: [ChangedFileEntry]
    let added: Int
    let removed: Int
    let matchedItem: ChatItem?
    let hold: () -> Void
    @State private var open = false

    private var matchedPath: String? {
        guard let item = matchedItem,
              case let .tool(tool) = item.body,
              case let .change(files)? = tool.detail
        else { return nil }
        return files.first?.path
    }

    var body: some View {
        VStack(alignment: .leading, spacing: 4) {
            Button {
                hold()
                open.toggle()
            } label: {
                HStack(spacing: 8) {
                    RailIconBadge(symbol: ChatWords.symbol(.edit))
                    Text("Changed \(files.count) files", bundle: .module)
                        .appTextStyle(.footnote).foregroundStyle(theme.colors.ink)
                        .lineLimit(1)
                    Spacer(minLength: 4)
                    HStack(spacing: 4) {
                        Text(verbatim: "+\(added)").foregroundStyle(theme.colors.ready)
                        Text(verbatim: "−\(removed)").foregroundStyle(theme.colors.danger)
                    }
                    .appTextStyle(.monoCaption)
                    Image(icon: .disclosure).font(mac: 8, ios: .caption2, weight: .bold)
                        .rotationEffect(.degrees(open ? 90 : 0)).foregroundStyle(theme.colors.inkFaint)
                }
                #if os(iOS)
                .frame(minHeight: 38)
                #else
                .frame(minHeight: 28)
                #endif
                .contentShape(Rectangle())
            }
            .buttonStyle(.plain)
            .chatFindOutline(matchedItem != nil)
            if open {
                ChangedFilesExplorer(files: files, findTarget: matchedPath, hold: hold).padding(.leading, 18).padding(.bottom, 6)
            }
        }
        .animation(theme.motion.snappy, value: open)
        .onChange(of: matchedItem?.id, initial: true) { _, id in
            if id != nil {
                open = true
            }
        }
    }
}

struct ChangedFilesExplorer: View {
    @Environment(\.theme) private var theme
    let files: [ChangedFileEntry]
    var findTarget: String?
    let hold: () -> Void
    @State private var filter = ""
    @State private var scope = ""
    @State private var openedId: String?

    var body: some View {
        if files.count == 1, let only = files.first {
            VStack(alignment: .leading, spacing: 4) {
                HStack(spacing: 6) {
                    Text(verbatim: only.displayPath).appTextStyle(.monoCaption).foregroundStyle(theme.colors.inkMuted)
                        .lineLimit(1).truncationMode(.middle)
                    Spacer(minLength: 4)
                    Text(verbatim: "+\(only.added)").appTextStyle(.monoCaption).foregroundStyle(theme.colors.ready)
                    Text(verbatim: "−\(only.removed)").appTextStyle(.monoCaption).foregroundStyle(theme.colors.danger)
                }
                ChangeLines(lines: only.lines, most: 40)
            }
        } else {
            let dirs = Self.topDirectories(files)
            let filtered = files.filter { file in
                (scope.isEmpty || file.topDirectory == scope) &&
                    (filter.isEmpty || file.displayPath.localizedCaseInsensitiveContains(filter))
            }
            VStack(alignment: .leading, spacing: 6) {
                if files.count > 8 {
                    HStack(spacing: 6) {
                        Image(icon: .search).font(mac: 10, ios: .caption).foregroundStyle(theme.colors.inkFaint)
                        TextField(text: $filter) { Text("Filter \(files.count) files", bundle: .module) }
                            .textFieldStyle(.plain).appTextStyle(.footnote)
                        if !filter.isEmpty {
                            Button { filter = "" } label: { Image(icon: .close).font(mac: 9, ios: .caption2) }
                                .buttonStyle(.plain).foregroundStyle(theme.colors.inkFaint)
                        }
                    }
                    .padding(.horizontal, 8).padding(.vertical, 5)
                    .well(Radius.sm)
                }

                if dirs.count > 1 {
                    ScrollView(.horizontal, showsIndicators: false) {
                        HStack(spacing: 2) {
                            scopeButton(title: String(localized: "All \(files.count)", bundle: .module), value: "")
                            ForEach(dirs, id: \.dir) { entry in
                                scopeButton(title: "\(entry.dir) (\(entry.count))", value: entry.dir)
                            }
                        }
                        .padding(3)
                        .background(theme.colors.well, in: Capsule())
                    }
                }

                SteadyScrollView {
                    LazyVStack(alignment: .leading, spacing: 2) {
                        ForEach(filtered) { file in
                            let expanded = openedId == file.id
                            VStack(alignment: .leading, spacing: 4) {
                                Button {
                                    hold()
                                    openedId = expanded ? nil : file.id
                                } label: {
                                    HStack(spacing: 6) {
                                        HStack(spacing: 0) {
                                            if !file.parentPath.isEmpty {
                                                Text(verbatim: file.parentPath).foregroundStyle(theme.colors.inkFaint)
                                            }
                                            Text(verbatim: file.fileName).foregroundStyle(theme.colors.ink)
                                        }
                                        .appTextStyle(.monoCaption).lineLimit(1).truncationMode(.head)
                                        Spacer(minLength: 4)
                                        Text(verbatim: "+\(file.added)").appTextStyle(.monoCaption).foregroundStyle(theme.colors.ready)
                                        Text(verbatim: "−\(file.removed)").appTextStyle(.monoCaption).foregroundStyle(theme.colors.danger)
                                    }
                                    #if os(iOS)
                                    .frame(minHeight: 38)
                                    #else
                                    .frame(minHeight: 26)
                                    #endif
                                    .padding(.leading, 6).padding(.trailing, 12)
                                    .background(expanded ? theme.colors.raised : Color.clear, in: RoundedRectangle(cornerRadius: Radius.xs))
                                    .contentShape(Rectangle())
                                }
                                .buttonStyle(.plain)
                                if expanded, !file.lines.isEmpty {
                                    ChangeLines(lines: file.lines, most: 40).padding(.bottom, 4)
                                }
                            }
                        }
                    }
                }
                .frame(maxHeight: 220).fixedSize(horizontal: false, vertical: true)
            }
            .padding(.leading, 10)
            .background(alignment: .leading) {
                Rectangle().fill(theme.colors.hairline).frame(width: 1).padding(.leading, 2)
            }
            .onChange(of: findTarget, initial: true) { _, target in
                guard let target else { return }
                if let hit = files.first(where: { $0.id == target || $0.path == target }) {
                    openedId = hit.id
                }
            }
        }
    }

    private func scopeButton(title: String, value: String) -> some View {
        let active = scope == value
        return Button {
            scope = value
        } label: {
            Text(verbatim: title).appTextStyle(.caption)
                .foregroundStyle(active ? theme.colors.ink : theme.colors.inkFaint)
                .padding(.horizontal, 9).controlHeight(22)
                .background {
                    if active {
                        RaisedBackground(shape: Capsule(), fill: theme.colors.raised, elevation: .resting)
                    }
                }
                .touchTarget(Capsule())
        }
        .buttonStyle(.plain)
    }

    private static func topDirectories(_ files: [ChangedFileEntry]) -> [(dir: String, count: Int)] {
        var order: [String] = []
        var counts: [String: Int] = [:]
        for file in files {
            let dir = file.topDirectory
            guard !dir.isEmpty else { continue }
            if counts[dir] == nil {
                order.append(dir)
            }
            counts[dir, default: 0] += 1
        }
        return order.prefix(6).map { ($0, counts[$0] ?? 0) }
    }
}
