import KodosiBridge
import SwiftUI

struct ChatTasks: View {
    @Environment(\.theme) private var theme
    let tasks: [ChatTask]
    @Binding var open: Bool

    var body: some View {
        let done = tasks.count { $0.state == .done }
        let current = tasks.first { $0.state == .working } ?? tasks.first { $0.state == .pending }
        DockFold(symbol: .tasks, hint: open ? Text("Hide the tasks", bundle: .module) : Text("Show the tasks", bundle: .module),
                 identifier: "chat.tasks", open: $open)
        {
            HStack(spacing: 7) {
                Text(verbatim: "\(done)/\(tasks.count)").font(mac: 11, ios: .caption, design: .monospaced).monospacedDigit()
                if !open, let current {
                    Text(verbatim: current.text).foregroundStyle(theme.colors.ink)
                }
            }
            .accessibilityElement()
            .accessibilityLabel(Text("Tasks: \(done) of \(tasks.count) done", bundle: .module))
        } rows: {
            VStack(alignment: .leading, spacing: 3) {
                ForEach(tasks.indices, id: \.self) { ChatTaskLine(task: tasks[$0]) }
            }
        }
        .animation(theme.motion.snappy, value: done)
    }
}

private struct ChatTaskLine: View {
    @Environment(\.theme) private var theme
    let task: ChatTask

    var body: some View {
        HStack(alignment: .firstTextBaseline, spacing: 7) {
            Group {
                switch task.state {
                case .done:
                    Image(icon: .check).foregroundStyle(theme.colors.ready)
                        .accessibilityLabel(Text("Done", bundle: .module))
                case .working:
                    Image(icon: .circle.fill).foregroundStyle(theme.colors.ink)
                case .pending:
                    Image(icon: .circle).foregroundStyle(theme.colors.inkFaint)
                }
            }
            .font(mac: 8, ios: .caption2, weight: .bold)
            .frame(width: 12)
            .contentTransition(.symbolEffect(.replace))
            Text(verbatim: task.text).appTextStyle(.footnote)
                .foregroundStyle(task.state == .working ? theme.colors.ink : theme.colors.inkMuted)
                .fixedSize(horizontal: false, vertical: true)
        }
        .animation(theme.motion.snappy, value: task.state)
        .accessibilityElement(children: .combine)
    }
}
