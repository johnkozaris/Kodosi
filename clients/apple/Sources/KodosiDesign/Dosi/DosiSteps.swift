import KodosiBridge
import SwiftUI

struct DosiThinking: View {
    var body: some View {
        WorkingLabel(text: Text("thinking", bundle: .module))
            .padding(.leading, 14).controlHeight(18)
            .accessibilityIdentifier("dosi.thinking")
    }
}

struct DosiMini: View {
    @Environment(DosiPlace.self) private var place
    @Environment(\.theme) private var theme
    let tool: DosiTool

    var body: some View {
        if tool.target?.kind == .terminals, !place.sessions().isEmpty {
            HStack(spacing: -5) {
                ForEach(place.sessions().prefix(3)) { AgentMark(session: $0, size: 14).cutOut() }
            }
        } else if tool.target?.kind == .projects, !place.projects().isEmpty {
            HStack(spacing: -5) {
                ForEach(place.projects().prefix(3)) { ProjectSigil(key: $0.id, size: 14).cutOut() }
            }
        } else if DosiTargetMark.shows(tool.target, in: place) {
            DosiTargetMark(target: tool.target, size: 14)
        } else {
            Image(icon: tool.symbol).font(.system(size: 7.5, weight: .bold)).foregroundStyle(theme.colors.inkMuted)
                .frame(width: 14, height: 14)
                .background(theme.colors.lifted, in: RoundedRectangle(cornerRadius: 4, style: .continuous))
        }
    }
}

/// The mark of the one session, project or agent that a step was about.
private struct DosiTargetMark: View {
    @Environment(DosiPlace.self) private var place
    let target: DosiTarget?
    let size: CGFloat

    @MainActor static func shows(_ target: DosiTarget?, in place: DosiPlace) -> Bool {
        switch target?.kind {
        case .terminal: target.flatMap { place.terminal($0.value) } != nil
        case .project, .agent: true
        default: false
        }
    }

    var body: some View {
        switch target?.kind {
        case .terminal:
            if let session = target.flatMap({ place.terminal($0.value) }) { AgentMark(session: session, size: size) }
        case .project: ProjectSigil(key: target.map { place.project($0.value)?.id ?? $0.value } ?? "", size: size)
        case .agent: AgentMark(kind: AgentKind(program: target?.value ?? ""), size: size)
        default: EmptyView()
        }
    }
}

struct DosiWork: View {
    @Environment(DosiPlace.self) private var place
    @Environment(\.theme) private var theme
    @Environment(\.chatFindTarget) private var findTarget
    let items: [DosiItem]
    let hold: () -> Void
    @State private var folds = TrailFolds()

    private let work: DosiRowPlan.Work
    private let marks: [DosiTool]
    private let touched: [DosiTarget]
    private let changed: [(DosiItem, DosiTool)]
    private var tools: [(DosiItem, DosiTool)] = []
    private var decisions: [(DosiItem, DosiQuestion)] = []
    private var thoughts: [String] = []
    private var rail: [DosiItem] = []

    init(items: [DosiItem], work: DosiRowPlan.Work, hold: @escaping () -> Void) {
        self.items = items
        self.work = work
        self.hold = hold
        // The offsets refer to this whole row, including reasoning and answers.
        func selected(_ offsets: [Int]) -> [(DosiItem, DosiTool)] {
            offsets.compactMap { index in
                guard items.indices.contains(index), case let .tool(tool) = items[index].body else { return nil }
                return (items[index], tool)
            }
        }
        marks = selected(work.marks).map(\.1)
        touched = selected(work.touched).compactMap(\.1.target)
        changed = selected(work.edits)
        for item in items {
            switch item.body {
            case let .tool(tool): tools.append((item, tool))
            case let .question(question): decisions.append((item, question))
            case let .reasoning(text, _, _):
                thoughts.append(text)
                continue
            case .text: break
            default: continue
            }
            rail.append(item)
        }
    }

    var body: some View {
        Trail(folds: $folds, failed: work.failed, duration: !work.running && work.seconds > 0 ? ChatWords.duration(UInt64(work.seconds) * 1000) : nil,
              steps: tools.isEmpty ? rail.count : tools.count, thoughts: thoughts,
              hasChips: !touched.isEmpty || !decisions.isEmpty || !changed.isEmpty,
              firstFailed: { tools.first { $0.1.status == .failed }?.0.id }, hold: hold)
        {
            if !marks.isEmpty {
                HStack(spacing: -4) {
                    ForEach(marks.enumerated(), id: \.offset) { _, tool in
                        DosiMini(tool: tool).cutOut()
                    }
                }
            }
            if let summary = work.summary {
                Spinner(size: 10)
                Text(verbatim: summary).appTextStyle(.footnote).foregroundStyle(theme.colors.ink).lineLimit(1)
            } else {
                TrailSummary(steps: tools.count, decisions: decisions.count, hasThought: !thoughts.isEmpty)
                    .foregroundStyle(theme.colors.inkMuted)
            }
        } below: {
            EmptyView()
        } chips: {
            ForEach(touched, id: \.self) { target in
                TrailChip(active: false) {
                    place.open(target)
                } label: {
                    if target.kind == .terminal, let session = place.terminal(target.value) {
                        AgentMark(session: session, size: 13)
                        Text(verbatim: session.name).lineLimit(1)
                    } else if target.kind == .project {
                        let project = place.project(target.value)
                        ProjectSigil(key: project?.id ?? target.value, size: 13)
                        Text(verbatim: project?.name ?? target.value).lineLimit(1)
                    } else {
                        Text(verbatim: target.value).lineLimit(1)
                    }
                    Image(icon: .open).font(mac: 8.5, ios: .caption2).foregroundStyle(theme.colors.inkFaint)
                }
            }
            if !decisions.isEmpty {
                TrailChip(active: folds.decisions) {
                    hold()
                    folds.decisions.toggle()
                } label: {
                    Image(icon: .check).font(mac: 8.5, ios: .caption2, weight: .bold).foregroundStyle(theme.colors.ready)
                    Text("\(decisions.count) decisions", bundle: .module)
                }
            }
            if !changed.isEmpty {
                TrailChip(active: folds.files) {
                    hold()
                    folds.files.toggle()
                } label: {
                    Text("Changed \(changed.count) files", bundle: .module)
                }
            }
        } details: {
            if folds.decisions, !decisions.isEmpty {
                VStack(alignment: .leading, spacing: 6) {
                    ForEach(decisions, id: \.0.id) { _, question in
                        VStack(alignment: .leading, spacing: 2) {
                            Text(verbatim: question.question).appTextStyle(.caption).foregroundStyle(theme.colors.inkFaint)
                            HStack(spacing: 5) {
                                Image(icon: question.answered ? .check : .empty).font(mac: 8.5, ios: .caption2, weight: .bold)
                                    .foregroundStyle(question.answered ? theme.colors.ready : theme.colors.inkFaint)
                                Text(verbatim: question.chosen).appTextStyle(.footnote).foregroundStyle(theme.colors.ink)
                            }
                        }
                    }
                }
                .trailBox()
            }
            if folds.files, !changed.isEmpty {
                VStack(alignment: .leading, spacing: 4) {
                    ForEach(changed, id: \.0.id) { _, tool in
                        HStack(spacing: 6) {
                            Image(icon: tool.action == .write ? .compose : .edit).font(mac: 9.5, ios: .caption2, weight: .semibold)
                                .foregroundStyle(theme.colors.inkFaint)
                            Text(verbatim: tool.target?.value ?? tool.words.step)
                                .appTextStyle(.monoCaption).foregroundStyle(theme.colors.ink)
                                .lineLimit(1).truncationMode(.head)
                        }
                    }
                }
                .trailBox()
            }
        } rail: {
            ForEach(rail) { item in
                DosiStepLine(item: item, reveal: item.id == folds.step || item.id == findTarget, hold: hold)
            }
        }
        .onChange(of: findTarget, initial: true) { _, target in
            guard let target, let matched = items.first(where: { $0.id == target }) else { return }
            folds.open = true
            switch matched.body {
            case .reasoning: folds.thought = true
            case .question: folds.decisions = true
            default: folds.show(step: nil)
            }
        }
    }
}

private extension DosiQuestion {
    var answered: Bool {
        answer?.isEmpty == false
    }

    var chosen: String {
        answered ? (answer ?? []).joined(separator: ", ") : String(localized: "not answered", bundle: .module)
    }
}

private extension View {
    func trailBox() -> some View {
        frame(maxWidth: .infinity, alignment: .leading).padding(10).well(Radius.sm).transition(.opacity)
    }

    /// Keeps marks that overlap apart.
    func cutOut() -> some View {
        modifier(CutOut())
    }
}

private struct CutOut: ViewModifier {
    @Environment(\.theme) private var theme

    func body(content: Content) -> some View {
        content.overlay { RoundedRectangle(cornerRadius: 4.2, style: .continuous).stroke(theme.colors.ground, lineWidth: 1.5) }
    }
}

struct DosiStepLine: View {
    @Environment(DosiPlace.self) private var place
    @Environment(\.theme) private var theme
    @Environment(\.dosiComputer) private var computer
    let item: DosiItem
    let reveal: Bool
    let hold: () -> Void

    private func openable(_ tool: DosiTool) -> Bool {
        if place.dosi.canvas(showing: tool, on: computer) != nil {
            return true
        }
        switch tool.target?.kind {
        case .terminal, .project, .terminals, .url:
            return true
        #if os(iOS)
            case .projects:
                return true
        #endif
        default:
            return false
        }
    }

    var body: some View {
        switch item.body {
        case let .tool(tool):
            StepRow(words: tool.words.step, help: tool.target?.value ?? "", code: true, strong: tool.status == .running,
                    failed: tool.status == .failed, opens: tool.output != nil, reveal: reveal,
                    go: openable(tool) ? { place.open(tool, of: computer) } : nil, hold: hold)
            {
                if tool.status != .failed, DosiTargetMark.shows(tool.target, in: place) {
                    RailBadge(halo: theme.colors.ground) { DosiTargetMark(target: tool.target, size: 18) }
                } else {
                    RailIconBadge(symbol: tool.status == .failed ? tool.action.symbol : tool.symbol,
                                  sign: tool.status == .failed ? .failed : nil, halo: theme.colors.ground)
                }
            } status: {
                if tool.status == .running { Spinner(size: 10) }
            } detail: {
                CodeTile(text: "", output: tool.output ?? "")
            }
        case let .text(text, _):
            Text(verbatim: text)
                .appTextStyle(.footnote).foregroundStyle(theme.colors.inkMuted)
                .textSelection(.enabled)
                .padding(.vertical, 4).padding(.leading, 4)
        case let .question(question):
            HStack(spacing: 8) {
                RailIconBadge(symbol: question.answered ? .check : .empty, halo: theme.colors.ground)
                Text(verbatim: "\(question.question) → \(question.chosen)")
                    .appTextStyle(.footnote).foregroundStyle(theme.colors.inkMuted)
                    .lineLimit(2)
            }
            .stepLineTarget()
        default:
            EmptyView()
        }
    }
}

struct DosiCanvasResult: View {
    @Environment(DosiPlace.self) private var place
    @Environment(\.theme) private var theme
    @Environment(\.chatFindTarget) private var findTarget
    let item: DosiItem
    let name: String
    let steps: [DosiItem]
    let hold: () -> Void
    @State private var open = false

    private var hasDetails: Bool {
        steps.contains { step in
            if case let .tool(tool) = step.body {
                return tool.output != nil
            }
            return false
        }
    }

    var body: some View {
        VStack(alignment: .leading, spacing: 3) {
            HStack(spacing: 12) {
                if case let .tool(tool) = item.body {
                    Button { place.open(tool, of: item.computer) } label: { CanvasFileTitle(name: name, available: true) }
                        .buttonStyle(.plain)
                        .accessibilityLabel(Text("Open \(name) on canvas", bundle: .module)).accessibilityIdentifier("dosi.canvas.file")
                }
                if hasDetails {
                    Button { hold(); open.toggle() } label: {
                        Text(open ? "Hide" : "Details", bundle: .module)
                            .appTextStyle(.caption).foregroundStyle(theme.colors.inkFaint)
                            .padding(.horizontal, 6).controlHeight(24).touchTarget(Rectangle())
                    }
                    .buttonStyle(.plain)
                    .accessibilityLabel(open ? Text("Hide the steps", bundle: .module) : Text("Show the steps", bundle: .module))
                }
            }
            .foregroundStyle(theme.colors.inkMuted)
            if open {
                VStack(alignment: .leading, spacing: 4) {
                    ForEach(steps) { step in
                        if case let .tool(tool) = step.body, let output = tool.output {
                            CodeTile(text: "", output: output)
                        }
                    }
                }
            }
        }
        .onChange(of: findTarget, initial: true) {
            _, id in if steps.contains(where: { $0.id == id }) {
                open = true
            }
        }
    }
}
