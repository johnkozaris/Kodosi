import KodosiBridge
import SwiftUI

enum WorkMark: Int {
    case done, quiet, failed, asking

    init(_ state: ChatToolState) {
        self = switch state {
        case .done: .done
        case .asking: .asking
        case .failed: .failed
        default: .quiet
        }
    }

    init(_ tool: ChatTool) {
        self.init(tool.state)
        if case let .agent(_, _, _, _, children)? = tool.detail {
            for child in children {
                self = including(WorkMark(child.state))
            }
        }
    }

    func including(_ other: Self) -> Self {
        rawValue >= other.rawValue ? self : other
    }

    var sign: StatusSign.Form? {
        switch self {
        case .failed: .failed
        case .asking: .question
        case .done, .quiet: nil
        }
    }
}

private enum TrailRailEntry: Identifiable {
    case item(ChatItem)
    case fileBatch(id: String, items: [ChatItem], files: [ChangedFileEntry])

    var id: String {
        switch self {
        case let .item(item): item.id
        case let .fileBatch(id, _, _): id
        }
    }

    static func entries(_ items: [ChatItem], batches: [ChatSpan]) -> [TrailRailEntry] {
        var result: [TrailRailEntry] = []
        var start = 0
        func steps(until end: Int) {
            for item in items[start ..< end] {
                if case .tool = item.body { result.append(.item(item)) }
            }
        }
        for batch in batches where batch.start >= start && batch.end > batch.start && batch.end <= items.count {
            steps(until: batch.start)
            let group = Array(items[batch.start ..< batch.end])
            result.append(.fileBatch(id: "files.\(group[0].id)", items: group, files: ChangedFileEntry.files(in: group)))
            start = batch.end
        }
        steps(until: items.count)
        return result
    }
}

struct ChatWork: View {
    @Environment(\.theme) private var theme
    @Environment(\.findHit) private var findHit
    let items: [ChatItem]
    let trail: ChatTrail
    let hold: () -> Void
    @Binding var openedThought: String?
    @RowState("folds") private var folds = TrailFolds()

    private var foldedThought: Bool {
        openedThought.map { thought in items.contains { $0.id == thought } } ?? false
    }

    private func isThought(_ item: ChatItem) -> Bool {
        if case .reasoning = item.body { true } else { false }
    }

    private func firstStep(_ found: (ChatTool) -> Bool) -> String? {
        items.first { item in
            if case let .tool(tool) = item.body { found(tool) } else { false }
        }?.id
    }

    var body: some View {
        let thoughts: [String] = folds.open ? items.compactMap { item in
            if case let .reasoning(text, _) = item.body { text } else { nil }
        } : []
        let changed = folds.open ? ChangedFileEntry.files(in: items) : []
        let hasChips = !changed.isEmpty || trail.helpers > 0
        let railShown = folds.open && (folds.rail || !hasChips && trail.failed == 0 && thoughts.isEmpty)
        Trail(folds: $folds, failed: trail.failed, duration: trail.ms >= 1000 ? ChatWords.duration(trail.ms) : nil, steps: trail.steps,
              thoughts: thoughts, foundThought: items.contains { $0.id == findHit?.target && isThought($0) }, hasChips: hasChips,
              firstFailed: { firstStep { WorkMark($0) == .failed && ChatStepDetail.shows($0) } }, hold: hold)
        {
            if trail.asking {
                StatusSign(form: .question, size: 10).accessibilityHidden(true)
                Text("Needs your answer", bundle: .module)
                    .appTextStyle(.footnote).foregroundStyle(theme.colors.accent).lineLimit(1)
            } else {
                TrailSummary(steps: trail.steps, decisions: trail.decisions, hasThought: trail.steps == 0)
                    .foregroundStyle(theme.colors.inkFaint)
            }
        } below: {
            ChatWorkPictures(items: items, showReferences: !railShown)
        } chips: {
            if !changed.isEmpty {
                TrailChip(active: folds.files) {
                    hold()
                    folds.files.toggle()
                } label: {
                    if changed.count == 1 {
                        Text(verbatim: changed[0].fileName)
                    } else {
                        Text("Changed \(changed.count) files", bundle: .module)
                    }
                    ChangeCount(changed)
                }
            }
            if trail.helpers > 0 {
                TrailChip(active: false) {
                    hold()
                    folds.show(step: firstStep { $0.kind == .agent })
                } label: {
                    Text("\(trail.helpers) helpers", bundle: .module)
                }
            }
        } details: {
            if folds.files, !changed.isEmpty {
                ChangedFilesExplorer(files: changed, findTarget: findHit?.filePath, hold: hold)
                    .transition(.opacity)
            }
        } rail: {
            ForEach(TrailRailEntry.entries(items, batches: trail.batches)) { entry in
                switch entry {
                case let .item(item):
                    ChatStepLine(item: item, reveal: item.id == folds.step || item.id == findHit?.target, hold: hold)
                        .foundOutline(item.id == findHit?.target)
                        .environment(\.rowName, item.id)
                case let .fileBatch(_, batch, files):
                    ChatFileBatchLine(files: files, match: batch.contains { $0.id == findHit?.target } ? findHit : nil, hold: hold)
                        .environment(\.rowName, entry.id)
                }
            }
        }
        .onChange(of: foldedThought, initial: true) { _, folded in
            guard folded else { return }
            folds.open = true
            folds.thought = true
            openedThought = nil
        }
        .onChange(of: findHit, initial: true) { _, hit in
            guard let hit, let matched = items.first(where: { $0.id == hit.target }) else { return }
            folds.open = true
            if isThought(matched) {
                folds.step = nil
                folds.thought = true
            } else {
                folds.show(step: nil)
            }
        }
    }
}

struct StepSymbol: View {
    @Environment(\.theme) private var theme
    @ScaledMetric(relativeTo: .caption) private var width: CGFloat = 15
    let kind: ChatToolKind
    var sign: StatusSign.Form?

    var body: some View {
        Group {
            if let sign {
                StatusSign(form: sign, size: 10)
            } else {
                Image(icon: kind.symbol).font(mac: 10, ios: .caption, weight: .semibold)
                    .foregroundStyle(theme.colors.inkFaint).accessibilityHidden(true)
            }
        }
        .frame(width: width)
    }
}

struct ChatStepLine: View {
    @Environment(\.chatDraft) private var chat
    let item: ChatItem
    let reveal: Bool
    let hold: () -> Void

    var body: some View {
        if case let .tool(tool) = item.body {
            let sign = WorkMark(tool).sign
            StepRow(words: tool.words, help: tool.target, code: [.command, .read, .edit, .write, .search].contains(tool.kind),
                    strong: tool.state.isOpen, failed: sign == .failed, opens: ChatStepDetail.shows(tool), reveal: reveal, hold: hold)
            {
                RailIconBadge(symbol: tool.kind.symbol, sign: sign)
            } status: {
                if sign == nil { ChatStepState(state: tool.state) }
            } detail: {
                ChatStepDetail(tool: tool, writing: chat?.writing(item.id))
            }
        }
    }
}

struct ChatStepState: View {
    @Environment(\.theme) private var theme
    let state: ChatToolState

    var body: some View {
        Group {
            switch state {
            case .denied: word(Text("denied", bundle: .module))
            case .stopped: word(Text("stopped", bundle: .module))
            default: EmptyView()
            }
        }
        .transition(AnyTransition.pop)
    }

    private func word(_ text: Text) -> some View {
        text.appTextStyle(.caption).fontWeight(.regular).foregroundStyle(theme.colors.inkFaint)
    }
}
