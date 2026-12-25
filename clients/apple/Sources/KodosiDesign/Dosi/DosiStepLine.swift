import KodosiBridge
import SwiftUI

struct DosiStepLine: View {
    @Environment(DosiPlace.self) private var place
    @Environment(\.theme) private var theme
    let item: DosiItem
    let reveal: Bool
    let hold: () -> Void

    private func openable(_ tool: DosiTool) -> Bool {
        if place.dosi.canvas(showing: item) != nil {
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
                    go: openable(tool) ? { place.open(item) } : nil, hold: hold)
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

extension DosiQuestion {
    var answered: Bool {
        answer?.isEmpty == false
    }

    var chosen: String {
        answered ? (answer ?? []).joined(separator: ", ") : String(localized: "not answered", bundle: .module)
    }
}
