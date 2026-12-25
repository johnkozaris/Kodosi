import KodosiBridge
import SwiftUI

/// What the person opened in a stretch of work.
struct TrailFolds: Equatable {
    var open = false
    var rail = false
    var thought = false
    var decisions = false
    var files = false
    /// The step that shows with its details.
    var step: String?

    mutating func show(step: String?) {
        self.step = step
        rail = true
    }
}

/// A stretch of work: a line that opens, chips for what stands out in it, what the chips show, and every step on a rail.
struct Trail<Summary: View, Below: View, Chips: View, Details: View, Steps: View>: View {
    @Environment(\.theme) private var theme
    @Binding var folds: TrailFolds
    let failed: Int
    let duration: String?
    let steps: Int
    let thoughts: [String]
    var foundThought = false
    let hasChips: Bool
    let firstFailed: () -> String?
    let hold: () -> Void
    @ContentBuilder let summary: Summary
    @ContentBuilder let below: Below
    @ContentBuilder let chips: () -> Chips
    @ContentBuilder let details: () -> Details
    @ContentBuilder let rail: () -> Steps

    var body: some View {
        // Without a chip there is nothing to choose, so the line opens on what it holds.
        let chipped = hasChips || (failed > 0 || !thoughts.isEmpty) && steps > 0
        VStack(alignment: .leading, spacing: 6) {
            header
            below
            if folds.open {
                VStack(alignment: .leading, spacing: 8) {
                    if chipped {
                        FlowLayout(spacing: 5) {
                            if failed > 0 {
                                TrailChip(active: false, caution: true) {
                                    hold()
                                    folds.show(step: firstFailed())
                                } label: {
                                    CautionDot()
                                    Text("\(failed) failed", bundle: .module)
                                }
                            }
                            if !thoughts.isEmpty {
                                TrailChip(active: folds.thought) {
                                    hold()
                                    folds.thought.toggle()
                                } label: {
                                    Text("Thought", bundle: .module)
                                }
                            }
                            chips()
                            AllStepsButton(open: $folds.rail, count: steps, hold: hold)
                        }
                    }
                    if folds.thought || !chipped, !thoughts.isEmpty {
                        ReasoningBox(texts: thoughts).foundOutline(foundThought).transition(.opacity)
                    }
                    details()
                    if folds.rail || !chipped, steps > 0 {
                        StepRail { rail() }
                    }
                }
                .transition(.opacity)
            }
        }
        .animation(theme.motion.snappy, value: folds)
    }

    private var header: some View {
        let hint = folds.open ? Text("Hide the steps", bundle: .module) : Text("Show the steps", bundle: .module)
        return Button {
            hold()
            folds.open.toggle()
        } label: {
            HStack(spacing: 6) {
                FoldChevron(open: folds.open)
                summary
                if failed > 0 {
                    CautionDot()
                    Text("\(failed) failed", bundle: .module)
                        .appTextStyle(.footnote).foregroundStyle(theme.colors.caution).fixedSize()
                }
                if let duration {
                    Text(verbatim: duration)
                        .appTextStyle(.footnote).foregroundStyle(theme.colors.inkFaint).fixedSize()
                }
                Spacer(minLength: 0)
            }
            .controlHeight(26).touchTarget(Rectangle())
        }
        .buttonStyle(.plain)
        .accessibilityValue(folds.open ? Text("Expanded", bundle: .module) : Text("Collapsed", bundle: .module))
        .help(hint)
        .accessibilityHint(hint)
    }
}

/// One step on the rail, with what came out of it once the person opens it.
struct StepRow<Badge: View, Status: View, Detail: View>: View {
    @Environment(\.theme) private var theme
    let words: String
    let help: String
    let code: Bool
    let strong: Bool
    let failed: Bool
    let opens: Bool
    let reveal: Bool
    /// Goes to what the step was about. A step without a detail does that as a whole.
    var go: (() -> Void)?
    let hold: () -> Void
    @ContentBuilder let badge: Badge
    @ContentBuilder let status: Status
    @ContentBuilder let detail: () -> Detail
    @RowState("open") private var open = false

    var body: some View {
        VStack(alignment: .leading, spacing: 4) {
            HStack(spacing: 8) {
                if opens {
                    Button {
                        hold()
                        open.toggle()
                    } label: {
                        line
                    }
                    .buttonStyle(.plain)
                } else if let go {
                    Button(action: go) { line }.buttonStyle(.plain)
                } else {
                    line
                }
                if let go {
                    Button(action: go) {
                        Image(icon: .open).font(mac: 10, ios: .caption)
                            .foregroundStyle(theme.colors.inkFaint)
                            .frame(width: 22).controlHeight(24).touchTarget(Rectangle())
                    }
                    .buttonStyle(.plain)
                }
            }
            .help(help)
            if open {
                detail().padding(.leading, 18).padding(.bottom, 6).transition(AnyTransition.unfold)
            }
        }
        .animation(theme.motion.snappy, value: open)
        .onChange(of: reveal, initial: true) { _, show in
            if show, opens { open = true }
        }
    }

    private var line: some View {
        HStack(spacing: 8) {
            badge
            Text(verbatim: words)
                .font(mac: code ? 11.5 : 12.5, ios: .footnote, design: code ? .monospaced : .default)
                .foregroundStyle(strong || failed ? theme.colors.ink : theme.colors.inkMuted)
                .lineLimit(1).truncationMode(.middle)
            Spacer(minLength: 4)
            status
            if failed { CautionDot() }
            if opens { FoldChevron(open: open) }
        }
        .stepLineTarget()
    }
}

struct TrailSummary: View {
    let steps: Int
    let decisions: Int
    let hasThought: Bool

    var body: some View {
        Text(verbatim: title).appTextStyle(.footnote).lineLimit(1)
    }

    private var title: String {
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

struct AllStepsButton: View {
    @Environment(\.theme) private var theme
    @Binding var open: Bool
    let count: Int
    let hold: () -> Void

    var body: some View {
        if count > 0 {
            Button {
                hold()
                open.toggle()
            } label: {
                HStack(spacing: 4) {
                    Text(open ? String(localized: "Hide steps", bundle: .module)
                        : String(localized: "All \(count) steps", bundle: .module))
                        .appTextStyle(.caption)
                    FoldChevron(open: open)
                }
                .foregroundStyle(theme.colors.inkFaint)
                .padding(.horizontal, 8).controlHeight(26).touchTarget(Rectangle())
            }
            .buttonStyle(.plain)
        }
    }
}

struct StepRail<Content: View>: View {
    @Environment(\.theme) private var theme
    @ContentBuilder let content: Content

    var body: some View {
        VStack(alignment: .leading, spacing: 2) { content }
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

extension View {
    func stepLineTarget() -> some View {
        #if os(iOS)
            let minimum: CGFloat = 38
        #else
            let minimum: CGFloat = 28
        #endif
        return frame(minHeight: minimum).contentShape(Rectangle())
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
