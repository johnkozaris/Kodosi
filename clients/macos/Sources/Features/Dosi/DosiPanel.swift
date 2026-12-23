import KodosiBridge
import KodosiDesign
import SwiftUI

struct DosiPanel: View {
    @Environment(AppDependencies.self) private var deps
    @Environment(\.theme) private var theme
    @State private var composing = false
    @State private var focusRequest = ComposerTextField.FocusRequest()
    @State private var finding = false
    @FocusedValue(\.inDosiThread) private var inThread

    private var focus: MessageFocus {
        MessageFocus($composing, request: $focusRequest)
    }

    var body: some View {
        VStack(spacing: 0) {
            DosiThread(listening: composing, finding: $finding).arrive(delay: 0.12, rise: 8)
                .focusedValue(\.inDosiThread, true)
            if deps.listener.target == nil {
                MeetingStatus().transition(AnyTransition.rise)
            }
            DosiComposer(focus: focus)
        }
        .onChange(of: deps.workbench.request) { _, request in
            guard request == .find(.dosi) else { return }
            deps.workbench.request = nil
            finding.toggle()
        }
        .animation(theme.motion.spring, value: deps.listener.busy)
        .animation(theme.motion.spring, value: deps.listener.audioIssue)
        .environment(deps.dosiPlace)
        .onAppear { deps.dosi.see() }
        .onChange(of: deps.dosi.items.last?.id) { _, _ in deps.dosi.see() }
        .onChange(of: deps.workbench.dosiAsked, initial: true) { _, asked in
            guard asked else { return }
            deps.workbench.dosiAsked = false
            focus.take()
        }
        .keepsKeys(.dosi, words: deps.dosi.draft, focused: composing || inThread == true, enabled: deps.canAskDosi) {
            if !finding { focus.take() }
        }
    }
}

private extension FocusedValues {
    /// Set while the keyboard is in Dosi's thread, as it is in the thread's find field.
    @Entry var inDosiThread: Bool?
}

extension DosiStore {
    var touched: [DosiTarget] {
        guard busy, let turn = items.last?.turn else { return [] }
        var targets: [DosiTarget] = []
        for item in items.reversed() where item.turn == turn {
            guard case let .tool(tool) = item.body, let target = tool.target, [.terminal, .project].contains(target.kind),
                  !targets.contains(target) else { continue }
            targets.append(target)
            if targets.count == 3 {
                break
            }
        }
        return targets.reversed()
    }
}

extension DosiTarget {
    var key: String {
        "\(kind.rawValue):\(value)"
    }
}
