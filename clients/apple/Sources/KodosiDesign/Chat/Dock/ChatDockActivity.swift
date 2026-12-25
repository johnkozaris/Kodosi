import KodosiBridge
import SwiftUI

struct ChatDockActivity: View {
    @Environment(\.theme) private var theme
    let chat: SessionChat
    let agent: AgentKind
    let tasks: [ChatTask]
    let helpers: [ChatHelper]
    let waiting: [ChatQueued]
    let showTerminal: () -> Void

    @State private var reading: String?
    @State private var tasksOpen = false
    @State private var helpersOpen = false
    @State private var saying: Set<String> = []

    var body: some View {
        ViewThatFits(in: .vertical) {
            rows.fixedSize(horizontal: false, vertical: true)
            SteadyScrollView { rows.scrollTargetLayout() }
                .scrollPosition(id: $reading)
                .defaultScrollAnchor(waiting.isEmpty ? .top : .bottom)
        }
    }

    private var rows: some View {
        let rise = AnyTransition.rise.animation(theme.motion.spring)
        return VStack(alignment: .leading, spacing: 8) {
            if !tasks.isEmpty {
                ChatTasks(tasks: tasks, open: $tasksOpen).transition(rise)
            }
            if !helpers.isEmpty {
                ChatHelpers(helpers: helpers, agent: agent, open: $helpersOpen, saying: $saying).transition(rise)
            }
            ForEach(waiting) { queued in
                ChatQueuedRow(chat: chat, queued: queued, agent: agent, showTerminal: showTerminal).transition(rise)
            }
        }
    }
}

/// A line above a message box that opens on a list.
struct DockFold<Title: View, Rows: View>: View {
    @Environment(\.theme) private var theme
    let symbol: KodosiIcon
    var hint = Text(verbatim: "")
    let identifier: String
    @Binding var open: Bool
    @ContentBuilder let title: Title
    @ContentBuilder let rows: () -> Rows

    var body: some View {
        VStack(alignment: .leading, spacing: 4) {
            Button { open.toggle() } label: {
                HStack(spacing: 7) {
                    Image(icon: symbol).font(mac: 10, ios: .caption, weight: .semibold).foregroundStyle(theme.colors.inkMuted)
                    title.appTextStyle(.footnote).foregroundStyle(theme.colors.inkMuted).lineLimit(1)
                    Spacer(minLength: 0)
                    FoldChevron(open: open)
                }
                .controlHeight(22).touchTarget(Rectangle())
            }
            .buttonStyle(.plain)
            .help(hint)
            .accessibilityValue(open ? Text("Expanded", bundle: .module) : Text("Collapsed", bundle: .module))
            .accessibilityHint(hint)
            .accessibilityIdentifier(identifier)
            if open {
                rows().padding(.leading, 2).padding(.bottom, 5).transition(AnyTransition.unfold)
            }
        }
        .padding(.horizontal, 10).padding(.vertical, 2)
        .background { BezelBackground(shape: RoundedRectangle(cornerRadius: 13, style: .continuous), fill: theme.colors.raised, bezel: .quiet) }
        .animation(theme.motion.snappy, value: open)
    }
}

private struct ChatHelpers: View {
    @Environment(\.theme) private var theme
    let helpers: [ChatHelper]
    let agent: AgentKind
    @Binding var open: Bool
    @Binding var saying: Set<String>

    var body: some View {
        DockFold(symbol: .agents, hint: open ? Text("Hide the helpers", bundle: .module) : Text("Show the helpers", bundle: .module),
                 identifier: "chat.helpers", open: $open)
        {
            Text("\(helpers.count) helpers work", bundle: .module)
        } rows: {
            VStack(alignment: .leading, spacing: 8) {
                ForEach(helpers) { helper in
                    ChatHelperLine(helper: helper, agent: agent, says: saying.contains(helper.id)) {
                        if saying.remove(helper.id) == nil {
                            saying.insert(helper.id)
                        }
                    }
                }
            }
        }
        .animation(theme.motion.snappy, value: saying)
    }
}

private struct ChatHelperLine: View {
    @Environment(\.theme) private var theme
    let helper: ChatHelper
    let agent: AgentKind
    let says: Bool
    let press: () -> Void

    var body: some View {
        if helper.said.isEmpty {
            content.accessibilityElement(children: .combine)
        } else {
            Button(action: press) { content }
                .buttonStyle(.plain)
                .help(says ? Text("Hide what the helper said", bundle: .module) : Text("Show what the helper said", bundle: .module))
                .accessibilityElement(children: .combine)
                .accessibilityHint(says ? Text("Hide what the helper said", bundle: .module) : Text("Show what the helper said", bundle: .module))
        }
    }

    private var content: some View {
        HStack(alignment: .top, spacing: 8) {
            AgentMark(kind: agent, size: 18, activity: .working).accessibilityHidden(true)
            VStack(alignment: .leading, spacing: 2) {
                title
                if helper.doing != nil || helper.steps > 0 {
                    HStack(spacing: 6) {
                        if let doing = helper.doing {
                            StepSymbol(kind: doing.kind)
                            Text(verbatim: doing.target).appTextStyle(.monoCaption).foregroundStyle(theme.colors.inkMuted)
                                .lineLimit(1).truncationMode(.middle)
                        }
                        if helper.steps > 0 {
                            Text("\(helper.steps) steps", bundle: .module).appTextStyle(.caption).fontWeight(.regular)
                                .foregroundStyle(theme.colors.inkFaint).monospacedDigit().fixedSize()
                        }
                    }
                }
                if says, !helper.said.isEmpty {
                    AgentLines(text: helper.said).appTextStyle(.footnote).foregroundStyle(theme.colors.inkMuted)
                        .lineLimit(6).padding(.top, 2)
                        .transition(.opacity)
                }
            }
            .frame(maxWidth: .infinity, alignment: .leading)
        }
        .contentShape(Rectangle())
    }

    private var title: some View {
        HStack(spacing: 0) {
            if !helper.name.isEmpty {
                Text(verbatim: helper.name).fontWeight(.semibold).foregroundStyle(theme.colors.ink).layoutPriority(1)
            }
            if !helper.task.isEmpty {
                Text(verbatim: helper.name.isEmpty ? helper.task : " \(helper.task)")
                    .foregroundStyle(helper.name.isEmpty ? theme.colors.ink : theme.colors.inkMuted)
                    .truncationMode(.tail)
            }
        }
        .appTextStyle(.footnote)
        .lineLimit(1)
    }
}
