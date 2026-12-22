import KodosiBridge
import SwiftUI

struct ChatLine: Identifiable, Equatable {
    enum Kind: Equatable {
        case day(Date)
        case row(ChatRow, lead: Bool)
        case now(lead: Bool)
    }

    let id: String
    let kind: Kind

    var person: (id: String, by: ChatPerson?)? {
        guard case let .row(row, _) = kind, case let .person(_, by) = row.kind else { return nil }
        return (id, by)
    }

    /// The row that closes an answer. The last one keeps its copy and read keys in view.
    var closesAnswer: Bool {
        guard case let .row(row, _) = kind else { return false }
        return switch row.kind {
        case let .answer(_, _, end), let .plan(_, _, end): end != nil
        case let .end(_, words): words != nil
        default: false
        }
    }
}

/// The list makes a part as a whole, and only the parts in sight. A message of a person begins one, and a long turn
/// has many.
private struct ChatPart: Identifiable {
    private static let mostLines = 30

    let id: String
    var lines: [ChatLine]

    static func parts(_ rows: [ChatRow], now: Bool) -> [ChatPart] {
        var parts: [ChatPart] = []
        let calendar = Calendar.current
        var day: DateInterval?
        var agentBefore = false
        func append(_ line: ChatLine) {
            if line.person != nil || (parts.last?.lines.count ?? mostLines) == mostLines {
                parts.append(ChatPart(id: line.id, lines: []))
            }
            parts[parts.count - 1].lines.append(line)
        }
        for row in rows {
            if let date = row.date, day.map({ date < $0.start || date >= $0.end }) ?? true {
                if day != nil {
                    append(ChatLine(id: "day.\(row.id)", kind: .day(date)))
                    agentBefore = false
                }
                day = calendar.dateInterval(of: .day, for: date)
            }
            let agent = row.isAgents
            append(ChatLine(id: row.id, kind: .row(row, lead: agent && !agentBefore)))
            agentBefore = agent
        }
        if now {
            append(ChatLine(id: "now", kind: .now(lead: !agentBefore)))
        }
        return parts
    }
}

extension ChatRow {
    var date: Date? {
        at > 0 ? Date(timeIntervalSince1970: TimeInterval(at) / 1000) : nil
    }

    var isAgents: Bool {
        switch kind {
        case .person: false
        case let .note(note): note != .compacted && note != .reverted
        case .answer, .plan, .work, .pictures, .end, .reasoning, .canvasFile, .sources: true
        }
    }
}

struct ChatThread: View {
    @Environment(\.onScreen) private var onScreen
    let chat: SessionChat
    let agent: AgentKind
    let me: String?
    @Binding var wantsNextTurn: Bool
    @Binding var finding: Bool
    @State private var query = ""

    var body: some View {
        let starting = chat.queued.first(where: \.starting)
        let history = chat.transcript(observing: onScreen)
        let rows = ChatRow.rows(history.rows, items: history.items, starting: starting)
        // Covered windows search the snapshot without subscribing to each streamed word.
        let candidates = finding && !query.isEmpty ? rows.flatMap { $0.findCandidates(query, streaming: onScreen) } : []
        ChatTranscript(chat: chat, agent: agent, me: me,
                       parts: ChatPart.parts(rows, now: chat.now != nil), starting: starting?.id,
                       candidates: candidates, wantsNextTurn: $wantsNextTurn, finding: $finding, query: $query)
    }
}

private struct ChatTranscript: View {
    @Environment(\.theme) private var theme
    @Environment(\.chatTileCount) private var tileCount
    @Environment(\.onScreen) private var onScreen
    @Environment(\.scenePhase) private var scenePhase
    let chat: SessionChat
    let agent: AgentKind
    let me: String?
    let parts: [ChatPart]
    let starting: String?
    let candidates: [ChatFindHit]
    @Binding var wantsNextTurn: Bool
    @Binding var finding: Bool
    @Binding var query: String
    @State private var match: ChatFindSelection?
    @State private var openedThought: String?
    @State private var following = true
    @State private var endShown = true
    @State private var position = ScrollPosition(edge: .bottom)

    var body: some View {
        let newest = parts.last { $0.lines.first?.person != nil }?.lines.first?.person
        let latest = parts.lazy.flatMap(\.lines).last(where: \.closesAnswer)?.id
        let hits = onScreen ? candidates.filter { $0.matches(query, in: chat) } : candidates
        let hit = ChatFindSelection(hits, query: query, keeping: match)?.hit
        let reveal = hit.map { "\(tileCount):\($0.row):\($0.target):\(query)" }
        return VStack(spacing: 0) {
            if finding {
                ChatFindBar(query: $query, hits: hits, selection: $match, close: { finding = false })
            }
            ScrollViewReader { reader in
                SteadyScrollView {
                    VStack(spacing: 0) {
                        LazyVStack(alignment: .leading, spacing: 0) {
                            ForEach(parts) { part in
                                VStack(alignment: .leading, spacing: 0) {
                                    ForEach(part.lines) { line in
                                        lineView(line, waiting: line.id == starting, latest: line.id == latest)
                                            .environment(\.chatFindQuery, hit?.row == line.id ? query : nil)
                                            .environment(\.chatFindHit, hit?.row == line.id ? hit : nil)
                                            .chatFindOutline(hit?.target == line.id)
                                    }
                                }
                                .id(part.id)
                            }
                        }
                        .environment(\.measuresProseBlocks, true)
                        .padding(.horizontal, 14).padding(.top, 6)
                        .chatColumn()
                        .scrollToChatLine($position, token: reveal)
                        // A lazy end marker can land beyond the last part as its estimated height changes.
                        Color.clear.frame(height: 16).id("latest")
                    }
                }
                .followsEnd($following, position: $position, atEnd: $endShown, holding: $finding)
                .defaultScrollAnchor(following && !finding ? .bottomLeading : nil, for: .sizeChanges)
                .scrollIndicators(.automatic)
                .scrollDismissesKeyboard(.interactively)
                .overlay {
                    let empty = chat.loaded && parts.isEmpty && !chat.working
                    ZStack {
                        if empty {
                            AgentMark(kind: agent, size: 40).accessibilityHidden(true).transition(.opacity)
                        }
                    }
                    .animation(theme.motion.fade, value: empty)
                }
                .onChange(of: onScreen) { _, shown in
                    if shown, following, !finding, !parts.isEmpty {
                        snapToEnd(reader)
                    }
                }
                .onChange(of: scenePhase) { _, phase in
                    if phase == .active, onScreen, following, !finding, !parts.isEmpty {
                        snapToEnd(reader)
                    }
                }
                .onChange(of: parts.isEmpty) { wasEmpty, isEmpty in
                    if wasEmpty, !isEmpty, following, !finding {
                        snapToEnd(reader)
                    }
                }
                .onChange(of: starting == nil && !chat.queued.isEmpty) { _, waiting in
                    if waiting {
                        wantsNextTurn = false
                    }
                }
                .onChange(of: chat.attachments.refusal) {
                    if chat.attachments.refusal != nil {
                        wantsNextTurn = false
                    }
                }
                .onChange(of: reveal) {
                    if let hit, let part = parts.first(where: { $0.lines.contains { $0.id == hit.row } }) {
                        following = false
                        reader.scrollTo(part.id, anchor: .top)
                    }
                }
                .onChange(of: newest?.id) { _, id in
                    let own = newest?.by == nil || me == nil || newest?.by?.id == me
                    if id != nil, !finding, following || (wantsNextTurn && own) || endShown {
                        toEnd()
                    }
                    if own || newest == nil {
                        wantsNextTurn = false
                    }
                }
                #if os(macOS)
                .onGeometryChange(for: CGFloat.self, of: { $0.size.height }) { before, height in
                    if height < before, following, !finding { snapToEnd(reader) }
                }
                #endif
            }
            ZStack {
                if !following, !endShown {
                    LatestKey(action: toEnd)
                }
            }
            .animation(theme.motion.spring, value: !following && !endShown)
        }
    }

    @ContentBuilder
    private func lineView(_ line: ChatLine, waiting: Bool, latest: Bool) -> some View {
        switch line.kind {
        case let .day(date):
            ProjectDayDivider(date: date)
        case let .row(row, lead):
            let content = ChatRowView(row: row, me: me, peers: chat.peers, latest: latest, hold: hold,
                                      openedThought: $openedThought).equatable()
            if row.isAgents {
                AgentTurnPart(agent: agent, lead: lead, time: row.date) { content }
            } else {
                let other = line.person?.by.map { me != nil && $0.id != me } ?? false
                content
                    .overlay(alignment: other ? .bottomLeading : .bottomTrailing) {
                        if waiting {
                            let status = Text("Waiting for \(agent.label)", bundle: .module)
                            Image(icon: .clock).font(mac: 9, ios: .caption2).foregroundStyle(theme.colors.inkFaint)
                                .help(status).accessibilityLabel(status)
                                .visualEffect { mark, proxy in mark.offset(y: proxy.size.height + 2) }
                        }
                    }
            }
        case let .now(lead):
            AgentTurnPart(agent: agent, lead: lead, time: .now) {
                ChatNowLine(chat: chat).padding(.top, lead ? 2 : 8)
            }
        }
    }

    private func toEnd() {
        following = true
        position.scrollTo(edge: .bottom)
    }

    private func snapToEnd(_ reader: ScrollViewProxy) {
        Task { @MainActor in
            guard following, !finding else { return }
            withTransaction(\.disablesAnimations, true) {
                reader.scrollTo("latest", anchor: .bottom)
                position.scrollTo(edge: .bottom)
            }
        }
    }

    /// An unchanged row keeps the action that it was drawn with. This one holds no copy of the conversation.
    private var hold: () -> Void {
        let following = $following
        return { following.wrappedValue = false }
    }
}
