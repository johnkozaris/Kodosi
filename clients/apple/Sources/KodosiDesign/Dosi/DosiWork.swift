import KodosiBridge
import SwiftUI

/// A stretch of work as one row that opens into its steps.
struct DosiWork: View {
    @Environment(DosiPlace.self) private var place
    @Environment(\.theme) private var theme
    @Environment(\.findTarget) private var findTarget
    let items: [DosiItem]
    let hold: () -> Void
    @RowState("folds") private var folds = TrailFolds()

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
        func selected(_ ids: [String]) -> [(DosiItem, DosiTool)] {
            ids.compactMap { id in
                guard let item = items.first(where: { $0.id == id }), case let .tool(tool) = item.body else { return nil }
                return (item, tool)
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
            summary
        } below: {
            EmptyView()
        } chips: {
            chips
        } details: {
            if folds.decisions, !decisions.isEmpty { decided }
            if folds.files, !changed.isEmpty { changedFiles }
        } rail: {
            ForEach(rail) { item in
                DosiStepLine(item: item, reveal: item.id == folds.step || item.id == findTarget, hold: hold)
                    .environment(\.rowName, item.id)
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

    /// What it was about, and what it does now or did in all.
    @ContentBuilder private var summary: some View {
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
    }

    @ContentBuilder private var chips: some View {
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
    }

    /// Each question with what the person said.
    private var decided: some View {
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

    private var changedFiles: some View {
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
}

private extension View {
    func trailBox() -> some View {
        frame(maxWidth: .infinity, alignment: .leading).padding(10).well(Radius.sm).transition(.opacity)
    }
}
