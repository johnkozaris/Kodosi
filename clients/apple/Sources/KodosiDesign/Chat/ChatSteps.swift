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
    @Environment(\.chatFindTarget) private var findTarget
    let items: [ChatItem]
    let trail: ChatTrail
    let hold: () -> Void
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
            Button {
                hold()
                open.toggle()
            } label: {
                HStack(alignment: .center, spacing: 6) {
                    Image(icon: .disclosure).font(mac: 8, ios: .caption2, weight: .bold)
                        .rotationEffect(.degrees(open ? 90 : 0)).foregroundStyle(theme.colors.inkFaint)
                    if trail.asking {
                        StatusSign(form: .question, size: 10).accessibilityHidden(true)
                        Text("Needs your answer", bundle: .module)
                            .appTextStyle(.footnote).foregroundStyle(theme.colors.accent)
                            .lineLimit(1)
                    } else if thoughtOnly {
                        Text("Thought", bundle: .module)
                            .appTextStyle(.footnote).foregroundStyle(theme.colors.inkFaint)
                            .lineLimit(1)
                    } else {
                        Text(verbatim: Self.headerSummary(steps: trail.steps, decisions: trail.decisions))
                            .appTextStyle(.footnote).foregroundStyle(theme.colors.inkFaint)
                            .lineLimit(1)
                    }
                    if trail.failed > 0 {
                        Circle().fill(theme.colors.caution).frame(width: 6, height: 6).accessibilityHidden(true)
                        Text("\(trail.failed) failed", bundle: .module)
                            .appTextStyle(.footnote).foregroundStyle(theme.colors.caution)
                            .lineLimit(1).fixedSize()
                    }
                    if trail.ms >= 1000 {
                        Text(verbatim: ChatWords.duration(trail.ms))
                            .appTextStyle(.footnote).foregroundStyle(theme.colors.inkFaint)
                            .lineLimit(1).fixedSize()
                    }
                    Spacer(minLength: 0)
                }
                .controlHeight(26).touchTarget(Rectangle())
            }
            .buttonStyle(.plain)
            .accessibilityValue(open ? Text("Expanded", bundle: .module) : Text("Collapsed", bundle: .module))
            .help(open ? Text("Hide the steps", bundle: .module) : Text("Show the steps", bundle: .module))
            .accessibilityHint(open ? Text("Hide the steps", bundle: .module) : Text("Show the steps", bundle: .module))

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
                            if trail.steps > 0 {
                                Button {
                                    hold()
                                    railOpen.toggle()
                                } label: {
                                    HStack(spacing: 4) {
                                        Text(railOpen ? String(localized: "Hide steps", bundle: .module)
                                            : String(localized: "All \(trail.steps) steps", bundle: .module))
                                            .appTextStyle(.caption)
                                        Image(icon: .disclosure).font(mac: 7.5, ios: .caption2, weight: .bold)
                                            .rotationEffect(.degrees(railOpen ? 90 : 0))
                                    }
                                    .foregroundStyle(theme.colors.inkFaint)
                                    .padding(.horizontal, 8).controlHeight(26).touchTarget(Rectangle())
                                }
                                .buttonStyle(.plain)
                            }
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
                        ChangedFilesExplorer(files: changedFiles, findTarget: findTarget, hold: hold)
                            .transition(.opacity)
                    }

                    if showRail, trail.steps > 0 {
                        VStack(alignment: .leading, spacing: 2) {
                            ForEach(TrailRailEntry.entries(items, batches: trail.batches)) { entry in
                                switch entry {
                                case let .item(item):
                                    ChatStepLine(item: item, hold: hold, reveal: item.id == attention || item.id == findTarget)
                                        .chatFindOutline(item.id == findTarget)
                                case let .fileBatch(_, batchItems, batchFiles):
                                    ChatFileBatchLine(files: batchFiles, added: entry.added, removed: entry.removed,
                                                      matchedItem: batchItems.first { $0.id == findTarget }, hold: hold)
                                }
                            }
                        }
                        .padding(.leading, 15)
                        .background(alignment: .leading) {
                            Rectangle().fill(theme.colors.hairline).frame(width: 1)
                                .padding(.leading, 10)
                                .padding(.vertical, 14)
                        }
                        .padding(.bottom, 4)
                        .transition(.opacity)
                    }
                }
                .transition(.opacity)
            }
        }
        .animation(theme.motion.snappy, value: open)
        .animation(theme.motion.snappy, value: railOpen)
        .animation(theme.motion.snappy, value: thoughtOpen)
        .animation(theme.motion.snappy, value: filesOpen)
        .onChange(of: findTarget, initial: true) { _, target in
            guard let target, let matched = items.first(where: { $0.id == target }) else { return }
            attention = nil
            open = true
            if case .reasoning = matched.body {
                thoughtOpen = true
            } else {
                railOpen = true
            }
        }
    }

    static func headerSummary(steps: Int, decisions: Int, hasThought: Bool = false) -> String {
        if steps == 0, decisions == 0, hasThought {
            return String(localized: "Thought", bundle: .module)
        }
        if steps == 0, decisions > 0 {
            return String(localized: "\(decisions) decisions", bundle: .module)
        }
        let stepsWords = String(localized: "\(steps) steps", bundle: .module)
        guard decisions > 0 else { return stepsWords }
        let decWords = String(localized: "\(decisions) decisions", bundle: .module)
        return "\(stepsWords), \(decWords)"
    }
}

struct TrailChip<Label: View>: View {
    @Environment(\.theme) private var theme
    let active: Bool
    var caution = false
    let action: () -> Void
    @ContentBuilder let label: () -> Label

    var body: some View {
        Button(action: action) {
            HStack(spacing: 5) {
                label()
            }
            .appTextStyle(.caption)
            .foregroundStyle(caution ? theme.colors.caution : active ? theme.colors.ink : theme.colors.inkMuted)
            .padding(.horizontal, 10)
            .controlHeight(26)
            .raisedCapsule(fill: active ? theme.colors.lifted : theme.colors.raised)
            .touchTarget(Capsule())
        }
        .buttonStyle(.plain)
    }
}

struct RailBadge<Content: View>: View {
    @Environment(\.theme) private var theme
    var halo: Color?
    @ContentBuilder let content: () -> Content

    var body: some View {
        content()
            .frame(width: 20, height: 20)
            .padding(2)
            .background(halo ?? theme.colors.chat, in: RoundedRectangle(cornerRadius: Radius.xs + 2, style: .continuous))
            .padding(.leading, -17)
    }
}

struct RailIconBadge: View {
    @Environment(\.theme) private var theme
    let symbol: KodosiIcon
    var sign: StatusSign.Form?
    var halo: Color?

    var body: some View {
        RailBadge(halo: halo) {
            Group {
                if let sign {
                    StatusSign(form: sign, size: 10)
                } else {
                    Image(icon: symbol).font(mac: 9.5, ios: .caption2, weight: .semibold)
                        .foregroundStyle(theme.colors.inkMuted).accessibilityHidden(true)
                }
            }
            .frame(width: 20, height: 20)
            .raised(Radius.xs, fill: theme.colors.raised)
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
        #if os(iOS)
        .frame(minHeight: 38)
        #else
        .frame(minHeight: 28)
        #endif
        .contentShape(Rectangle())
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
