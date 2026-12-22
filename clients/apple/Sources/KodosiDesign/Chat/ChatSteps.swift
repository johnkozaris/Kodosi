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

    var added: Int {
        guard case let .fileBatch(_, _, files) = self else { return 0 }
        return files.reduce(0) { $0 + $1.added }
    }

    var removed: Int {
        guard case let .fileBatch(_, _, files) = self else { return 0 }
        return files.reduce(0) { $0 + $1.removed }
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
    @Environment(\.chatFindHit) private var findHit
    let items: [ChatItem]
    let trail: ChatTrail
    let hold: () -> Void
    @Binding var openedThought: String?
    private var findTarget: String? { findHit?.target }
    private var foldedThought: Bool {
        guard let openedThought else { return false }
        return items.contains { $0.id == openedThought }
    }

    @State private var open = false
    @State private var railOpen = false
    @State private var thoughtOpen = false
    @State private var filesOpen = false
    @State private var attention: String?

    var body: some View {
        let reasoningTexts = open ? items.compactMap { item -> String? in
            if case let .reasoning(text, _) = item.body { return text }
            return nil
        } : []
        let changedFiles = open ? ChangedFileEntry.files(in: items) : []
        let thoughtOnly = trail.steps == 0
        let hasChips = !thoughtOnly && (trail.failed > 0 || !reasoningTexts.isEmpty || !changedFiles.isEmpty || trail.helpers > 0)
        let showRail = !hasChips || railOpen

        VStack(alignment: .leading, spacing: 6) {
            TrailHeader(open: $open, failed: trail.failed, duration: trail.ms >= 1000 ? ChatWords.duration(trail.ms) : nil, hold: hold) {
                if trail.asking {
                    StatusSign(form: .question, size: 10).accessibilityHidden(true)
                    Text("Needs your answer", bundle: .module)
                        .appTextStyle(.footnote).foregroundStyle(theme.colors.accent).lineLimit(1)
                } else {
                    TrailSummary(steps: trail.steps, decisions: trail.decisions, hasThought: thoughtOnly)
                        .foregroundStyle(theme.colors.inkFaint)
                }
            }

            ChatWorkPictures(items: items, showReferences: !open || !showRail)

            if open {
                VStack(alignment: .leading, spacing: 8) {
                    if hasChips {
                        FlowLayout(spacing: 5) {
                            if trail.failed > 0 {
                                TrailChip(active: false, caution: true) {
                                    hold()
                                    attention = items.first {
                                        if case let .tool(tool) = $0.body {
                                            return WorkMark(tool) == .failed && ChatStepDetail.shows(tool)
                                        }
                                        return false
                                    }?.id
                                    railOpen = true
                                } label: {
                                    Circle().fill(theme.colors.caution).frame(width: 6, height: 6)
                                    Text("\(trail.failed) failed", bundle: .module)
                                }
                            }
                            if !reasoningTexts.isEmpty {
                                TrailChip(active: thoughtOpen) {
                                    hold()
                                    thoughtOpen.toggle()
                                } label: {
                                    Text("Thought", bundle: .module)
                                }
                            }
                            if !changedFiles.isEmpty {
                                let added = changedFiles.reduce(0) { $0 + $1.added }
                                let removed = changedFiles.reduce(0) { $0 + $1.removed }
                                TrailChip(active: filesOpen) {
                                    hold()
                                    filesOpen.toggle()
                                } label: {
                                    if changedFiles.count == 1 {
                                        Text(verbatim: changedFiles[0].fileName)
                                    } else {
                                        Text("Changed \(changedFiles.count) files", bundle: .module)
                                    }
                                    Text(verbatim: "+\(added)").foregroundStyle(theme.colors.ready)
                                    Text(verbatim: "−\(removed)").foregroundStyle(theme.colors.danger)
                                }
                            }
                            if trail.helpers > 0 {
                                TrailChip(active: false) {
                                    hold()
                                    attention = items.first {
                                        if case let .tool(tool) = $0.body {
                                            return tool.kind == .agent
                                        }
                                        return false
                                    }?.id
                                    railOpen = true
                                } label: {
                                    Text("\(trail.helpers) helpers", bundle: .module)
                                }
                            }
                            AllStepsButton(open: $railOpen, count: trail.steps, hold: hold)
                        }
                    }

                    if thoughtOnly || thoughtOpen, !reasoningTexts.isEmpty {
                        ReasoningBox(texts: reasoningTexts)
                            .chatFindOutline(items.contains { item in
                                guard item.id == findTarget, case .reasoning = item.body else { return false }
                                return true
                            })
                            .transition(.opacity)
                    }

                    if filesOpen, !changedFiles.isEmpty {
                        ChangedFilesExplorer(files: changedFiles, findTarget: findHit?.filePath, hold: hold)
                            .transition(.opacity)
                    }

                    if showRail, trail.steps > 0 {
                        StepRail {
                            ForEach(TrailRailEntry.entries(items, batches: trail.batches)) { entry in
                                switch entry {
                                case let .item(item):
                                    ChatStepLine(item: item, hold: hold, reveal: item.id == attention || item.id == findTarget)
                                        .chatFindOutline(item.id == findTarget)
                                case let .fileBatch(_, batchItems, batchFiles):
                                    ChatFileBatchLine(files: batchFiles, added: entry.added, removed: entry.removed,
                                                      match: batchItems.contains { $0.id == findTarget } ? findHit : nil, hold: hold)
                                }
                            }
                        }
                    }
                }
                .transition(.opacity)
            }
        }
        .animation(theme.motion.snappy, value: open)
        .animation(theme.motion.snappy, value: railOpen)
        .animation(theme.motion.snappy, value: thoughtOpen)
        .animation(theme.motion.snappy, value: filesOpen)
        .onChange(of: foldedThought, initial: true) { _, folded in
            guard folded else { return }
            open = true
            thoughtOpen = true
            openedThought = nil
        }
        .onChange(of: findHit, initial: true) { _, hit in
            guard let hit, let matched = items.first(where: { $0.id == hit.target }) else { return }
            attention = nil
            open = true
            if case .reasoning = matched.body {
                thoughtOpen = true
            } else {
                railOpen = true
            }
        }
    }
}

struct StepSymbol: View {
    @Environment(\.theme) private var theme
    let kind: ChatToolKind
    var sign: StatusSign.Form?

    var body: some View {
        Group {
            if let sign {
                StatusSign(form: sign, size: 10)
            } else {
                Image(icon: ChatWords.symbol(kind)).font(mac: 10, ios: .caption, weight: .semibold)
                    .foregroundStyle(theme.colors.inkFaint).accessibilityHidden(true)
            }
        }
        .frame(width: 15)
    }
}

struct ChatStepLine: View {
    @Environment(\.chatDraft) private var chat
    @Environment(\.theme) private var theme
    let item: ChatItem
    let hold: () -> Void
    let reveal: Bool
    @State private var open = false

    var body: some View {
        switch item.body {
        case let .tool(tool):
            VStack(alignment: .leading, spacing: 4) {
                if ChatStepDetail.shows(tool) {
                    Button {
                        hold()
                        open.toggle()
                    } label: {
                        line(tool, opens: true).touchTarget(Rectangle())
                    }
                    .buttonStyle(.plain)
                    .help(tool.target)
                } else {
                    line(tool, opens: false).help(tool.target)
                }
                if open {
                    ChatStepDetail(tool: tool, writing: chat?.writing(item.id))
                        .padding(.leading, 18).padding(.bottom, 6).transition(AnyTransition.unfold)
                }
            }
            .animation(theme.motion.snappy, value: open)
            .onChange(of: reveal, initial: true) { _, show in
                if show { open = true }
            }
        default:
            EmptyView()
        }
    }

    private func line(_ tool: ChatTool, opens: Bool) -> some View {
        let sign = WorkMark(tool).sign
        let isFailed = sign == .failed
        return HStack(spacing: 8) {
            RailIconBadge(symbol: ChatWords.symbol(tool.kind), sign: sign)
            Text(verbatim: ChatWords.step(tool))
                .font(mac: Self.code(tool) ? 11.5 : 12.5, ios: .footnote, design: Self.code(tool) ? .monospaced : .default)
                .foregroundStyle(tool.state.isOpen || isFailed ? theme.colors.ink : theme.colors.inkMuted)
                .lineLimit(1).truncationMode(.middle)
            Spacer(minLength: 4)
            if sign == nil {
                ChatStepState(state: tool.state)
            }
            if isFailed {
                Circle().fill(theme.colors.caution).frame(width: 6, height: 6).accessibilityHidden(true)
            }
            if opens {
                Image(icon: .disclosure).font(mac: 8, ios: .caption2, weight: .bold)
                    .rotationEffect(.degrees(open ? 90 : 0)).foregroundStyle(theme.colors.inkFaint)
            }
        }
        .stepLineTarget()
    }

    private static func code(_ tool: ChatTool) -> Bool {
        [.command, .read, .edit, .write, .search].contains(tool.kind)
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
