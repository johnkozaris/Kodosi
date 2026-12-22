import KodosiBridge
import KodosiLinks
import SwiftUI

private struct DosiRow: Identifiable, Equatable {
    enum Kind: Equatable {
        case divider(String)
        case item(DosiItem)
        case work([DosiItem], DosiRowPlan.Work)
        case file(DosiItem, name: String, steps: [DosiItem])
        case footer(text: String, itemId: String)
    }

    let id: String
    let kind: Kind
    let startsTurn: Bool

    var computer: String? {
        switch kind {
        case .divider, .footer: nil
        case let .item(item): item.computer
        case let .work(items, _): items.first?.computer
        case let .file(item, _, _): item.computer
        }
    }

    @MainActor func matches(_ query: String, in dosi: DosiStore?) -> [ChatFindHit] {
        switch kind {
        case .divider, .footer:
            return []
        case let .item(item):
            return Self.itemMatches(item, query: query, in: dosi) ? [ChatFindHit(row: id, target: item.id)] : []
        case let .work(items, _):
            return items.compactMap { Self.itemMatches($0, query: query, in: dosi) ? ChatFindHit(row: id, target: $0.id) : nil }
        case let .file(_, name, items):
            let matched = items.compactMap { Self.itemMatches($0, query: query, in: dosi) ? ChatFindHit(row: id, target: $0.id) : nil }
            if !matched.isEmpty {
                return matched
            }
            return name.localizedCaseInsensitiveContains(query) ? [ChatFindHit(row: id, target: id)] : []
        }
    }

    @MainActor private static func itemMatches(_ item: DosiItem, query: String, in dosi: DosiStore?) -> Bool {
        let words: [String] = switch item.body {
        case let .person(text, attachments): [text] + attachments.map(\.name)
        case let .text(text, _), let .reasoning(text, _, _): [dosi?.writing(item.id)?.text ?? text]
        case let .tool(tool): [tool.target?.value, tool.text, tool.output].compactMap(\.self)
        case let .notice(notice): [notice.text ?? ""]
        case let .question(question): [question.question] + question.options + (question.answer ?? [])
        }
        return words.contains { $0.localizedCaseInsensitiveContains(query) }
    }

    @MainActor static func visible(in dosi: DosiStore) -> [DosiRow] {
        let items = dosi.items
        let now = Date.now
        let calendar = Calendar.current
        var result: [DosiRow] = []
        var shownDivider: String?
        for line in dosi.rows {
            guard let index = line.items.first else { continue }
            let item = items[index]
            if let start = line.start {
                let previous = start > 0 ? items[start - 1] : nil
                if let label = divider(after: previous, before: items[start], now: now, calendar: calendar), label != shownDivider {
                    result.append(DosiRow(id: "divider.\(items[start].id)", kind: .divider(label), startsTurn: false))
                    shownDivider = label
                }
            }
            let starts = line.start != nil
            switch line.kind {
            case .item:
                result.append(DosiRow(id: item.id, kind: .item(item), startsTurn: starts))
            case .work:
                guard let work = line.work else { continue }
                result.append(DosiRow(id: "work.\(item.id)", kind: .work(line.items.map { items[$0] }, work), startsTurn: starts))
            case .file:
                let kind = Kind.file(item, name: line.fileName ?? "", steps: line.items.map { items[$0] })
                result.append(DosiRow(id: item.id, kind: kind, startsTurn: starts))
            case .footer:
                if case let .text(text, _) = item.body {
                    result.append(DosiRow(id: "foot.\(item.id)", kind: .footer(text: text, itemId: item.id), startsTurn: false))
                }
            }
        }
        return result
    }

    private static func label(_ date: Date, now: Date, calendar: Calendar) -> String {
        if calendar.isDate(date, inSameDayAs: now) {
            let hour = calendar.component(.hour, from: date)
            if hour < 12 {
                return String(localized: "this morning", bundle: .module)
            }
            return hour < 17 ? String(localized: "this afternoon", bundle: .module) : String(localized: "this evening", bundle: .module)
        }
        if let yesterday = calendar.date(byAdding: .day, value: -1, to: now), calendar.isDate(date, inSameDayAs: yesterday) {
            return String(localized: "yesterday", bundle: .module)
        }
        if let days = calendar.dateComponents([.day], from: date, to: now).day, days < 7 {
            let weekday = date.formatted(.dateTime.weekday(.wide))
            return Locale.current.language.languageCode == .english ? weekday.lowercased() : weekday
        }
        return date.formatted(.dateTime.day().month(.abbreviated))
    }

    private static func divider(after previous: DosiItem?, before item: DosiItem, now: Date, calendar: Calendar) -> String? {
        if let previous, calendar.isDate(item.date, inSameDayAs: previous.date), item.date.timeIntervalSince(previous.date) < 3600 {
            return nil
        }
        return label(item.date, now: now, calendar: calendar)
    }
}

public struct DosiThread: View {
    @Environment(DosiPlace.self) private var place
    @Environment(\.theme) private var theme
    @Environment(\.onScreen) private var onScreen
    @Environment(\.scenePhase) private var scenePhase
    let listening: Bool
    @Binding var finding: Bool
    @State private var query = ""
    @State private var match: ChatFindSelection?
    @State private var following = true
    @State private var restoringEarlier = false
    @State private var position = ScrollPosition(edge: .bottom)
    @State private var thinking = false

    private static let row = AnyTransition.asymmetric(
        insertion: .opacity.combined(with: .offset(y: 8)).combined(with: .scale(scale: 0.97, anchor: .bottom)),
        removal: .opacity.combined(with: .offset(y: -12)),
    )

    public init(listening: Bool, finding: Binding<Bool>) {
        self.listening = listening
        _finding = finding
    }

    public var body: some View {
        let items = place.dosi.items
        let welcome = items.isEmpty && place.dosi.snapshot != nil
        let live = place.dosi.busy ? items.last?.turn : nil
        let rows = DosiRow.visible(in: place.dosi)
        let hits = finding && !query.isEmpty ? rows.flatMap { $0.matches(query, in: onScreen ? place.dosi : nil) } : []
        let hit = ChatFindSelection(hits, query: query, keeping: match)?.hit
        let person = items.last {
            if case .person = $0.body {
                true
            } else {
                false
            }
        }?.id
        let lastReply = items.last {
            if case .text = $0.body {
                true
            } else {
                false
            }
        }?.id
        let deferredFooterIds = Set(rows.compactMap { row -> String? in
            if case let .footer(_, itemId) = row.kind {
                return itemId
            }
            return nil
        })
        let starts = items.last.map { last in
            if case .person = last.body {
                return true
            }
            return false
        } ?? true
        ScrollViewReader { proxy in
            VStack(spacing: 0) {
                if finding {
                    ChatFindBar(query: $query, hits: hits, selection: $match, close: { finding = false })
                }
                SteadyScrollView {
                    VStack(spacing: 0) {
                        if welcome {
                            DosiWelcome(listening: listening).transition(.opacity)
                        }
                        LazyVStack(alignment: .leading, spacing: 0) {
                            if place.dosi.earlier, let first = items.first {
                                Button {
                                    following = false
                                    restoringEarlier = true
                                    let anchor = first.id
                                    Task {
                                        defer { restoringEarlier = false }
                                        guard await (try? place.dosi.loadEarlier()) != nil, restoringEarlier, !following, !finding,
                                              place.dosi.items.first?.id != anchor else { return }
                                        let target = DosiRow.visible(in: place.dosi).first { row in
                                            switch row.kind {
                                            case .divider, .footer: false
                                            case let .item(item): item.id == anchor
                                            case let .work(run, _): run.contains { $0.id == anchor }
                                            case let .file(first, _, steps): first.id == anchor || steps.contains { $0.id == anchor }
                                            }
                                        }?.id
                                        if let target {
                                            withTransaction(\.disablesAnimations, true) {
                                                position.scrollTo(id: target, anchor: .top)
                                            }
                                        }
                                    }
                                } label: { Label { Text("Earlier", bundle: .module) } icon: { Image(icon: .arrowUp) } }
                                    .buttonStyle(.kodosi(.ghost, size: .small)).frame(maxWidth: .infinity)
                                    .disabled(place.dosi.loadingEarlier).padding(.bottom, 4)
                                    .accessibilityIdentifier("dosi.earlier")
                            }
                            ForEach(rows) { row in
                                DosiRowView(row: row, live: live, deferFooter: deferredFooterIds.contains(row.id),
                                            find: { finding = true }, hold: { following = false })
                                    .equatable()
                                    .overlay {
                                        if hit?.row == row.id {
                                            RoundedRectangle(cornerRadius: Radius.sm).strokeBorder(theme.colors.accent, lineWidth: 1).allowsHitTesting(false)
                                        }
                                    }
                                    .id(row.id).transition(Self.row)
                            }
                            if thinking, place.dosi.pending {
                                DosiTurnRow(turn: "", starts: starts, live: "") { DosiThinking() }
                                    .transition(.asymmetric(insertion: Self.row, removal: .opacity))
                            }
                            if let remote = place.dosi.snapshot?.remote, place.dosi.state == .working {
                                DosiAway(computer: remote.computer).padding(.top, 12).transition(AnyTransition.rise)
                            }
                        }
                        .scrollTargetLayout()
                        .padding(.horizontal, 14).padding(.top, welcome ? 0 : 10).padding(.bottom, welcome ? 0 : 8)
                        .animation(theme.motion.spring, value: rows.last?.id)
                        .animation(theme.motion.spring, value: place.dosi.pending)
                        Color.clear.frame(height: 1).id("latest")
                    }
                    .animation(theme.motion.fade, value: welcome)
                }
                .environment(\.chatFindTarget, hit?.target)
                .environment(\.lastDosiReply, lastReply)
                .followsEnd($following, position: $position, holding: $finding) {
                    if restoringEarlier { restoringEarlier = false }
                }
                .defaultScrollAnchor(welcome ? .center : .bottom, for: .alignment)
                .defaultScrollAnchor(following && !finding ? .bottom : nil, for: .sizeChanges)
                .onDisappear { restoringEarlier = false }
                .onChange(of: finding) { restoringEarlier = false }
                .onChange(of: hit) { _, selected in
                    if let selected {
                        following = false; proxy.scrollTo(selected.row, anchor: .center)
                    }
                }
                .onChange(of: person) { before, next in
                    if next != nil, before != nil, following, !finding {
                        proxy.scrollTo("latest", anchor: .bottom)
                    }
                }
                .scrollIndicators(.automatic)
                .scrollDismissesKeyboard(.interactively)
                .task(id: place.dosi.pending) {
                    guard place.dosi.pending else {
                        thinking = false
                        return
                    }
                    if !starts {
                        try? await Task.sleep(for: .milliseconds(600))
                    }
                    if !Task.isCancelled {
                        withAnimation(theme.motion.spring) { thinking = true }
                    }
                }
                .onChange(of: place.dosi.snapshot?.conversation?.id) { _, _ in
                    restoringEarlier = false
                    following = true
                }
                .onChange(of: onScreen) { _, shown in
                    if shown, following, !finding, !rows.isEmpty {
                        Task { @MainActor in
                            guard following, !finding else { return }
                            withTransaction(\.disablesAnimations, true) {
                                proxy.scrollTo("latest", anchor: .bottom)
                                position.scrollTo(edge: .bottom)
                            }
                        }
                    }
                }
                .onChange(of: scenePhase) { _, phase in
                    if phase == .active, onScreen, following, !finding, !rows.isEmpty {
                        Task { @MainActor in
                            guard following, !finding else { return }
                            withTransaction(\.disablesAnimations, true) {
                                proxy.scrollTo("latest", anchor: .bottom)
                                position.scrollTo(edge: .bottom)
                            }
                        }
                    }
                }
                .overlay(alignment: .bottom) {
                    ZStack {
                        if !following, !items.isEmpty {
                            LatestKey {
                                restoringEarlier = false
                                following = true
                                withAnimation(theme.motion.soft) { proxy.scrollTo("latest", anchor: .bottom) }
                            }
                        }
                    }
                    .animation(theme.motion.spring, value: following)
                }
            }
        }
    }
}

private struct DosiRowView: View, Equatable {
    @Environment(DosiPlace.self) private var place
    @Environment(\.theme) private var theme
    @Environment(\.lastDosiReply) private var lastReply
    let row: DosiRow
    let live: String?
    let deferFooter: Bool
    let find: () -> Void
    let hold: () -> Void

    static func == (lhs: Self, rhs: Self) -> Bool {
        lhs.row == rhs.row && lhs.live == rhs.live && lhs.deferFooter == rhs.deferFooter
    }

    var body: some View {
        content.environment(\.dosiComputer, row.computer).environment(\.openURL, OpenURLAction { url in
            let clicked = ClickedLink(url.written, otherComputer: row.computer)
            if case let .open(target) = clicked.decision {
                #if os(macOS)
                    if ExternalOpen.openIfIsolated(target) {
                        return .handled
                    }
                #endif
                return .systemAction(target)
            }
            clicked.reviewInKeyWindow(from: .terminal)
            return .handled
        })
    }

    @ContentBuilder private var content: some View {
        switch row.kind {
        case let .divider(label):
            LabeledDivider(label: label).padding(.top, 14).padding(.bottom, 2)
        case let .item(item):
            if case let .person(text, attachments) = item.body {
                let waiting = place.dosi.waiting(item)
                VStack(alignment: .trailing, spacing: 4) {
                    PersonBubble(text: text, files: attachments.map(\.name))
                    if let waiting {
                        DosiWaiting(item: item, ask: waiting).transition(AnyTransition.rise)
                    }
                }
                .padding(.top, 12)
                .animation(theme.motion.snappy, value: waiting)
            } else {
                DosiTurnRow(turn: item.turn, starts: row.startsTurn, live: live) {
                    DosiItemContent(item: item, deferFooter: deferFooter, find: find, hold: hold)
                }
            }
        case let .work(items, work):
            DosiTurnRow(turn: items[0].turn, starts: row.startsTurn, live: live) {
                DosiWork(items: items, work: work, hold: hold)
            }
        case let .file(item, name, steps):
            DosiTurnRow(turn: item.turn, starts: row.startsTurn, live: live) {
                DosiCanvasResult(item: item, name: name, steps: steps, hold: hold)
            }
        case let .footer(text, itemId):
            if lastReply == itemId {
                DosiTurnRow(turn: "", starts: false, live: live) {
                    MessageKeys(text: text, row: itemId, scope: "dosi") { words in
                        place.dosi.ask(about: words.components(separatedBy: .newlines).map { "> " + $0 }.joined(separator: "\n") + "\n\n")
                    }
                }
            }
        }
    }
}

struct DosiTurnRow<Content: View>: View {
    @Environment(DosiPlace.self) private var place
    let turn: String
    let starts: Bool
    let live: String?
    @ContentBuilder let content: Content

    var body: some View {
        HStack(alignment: .top, spacing: 8) {
            ZStack {
                if starts {
                    DosiFace(mood: live == turn ? place.dosi.mood() : .resting, size: 20, still: true)
                }
            }
            .frame(width: 20)
            content.frame(maxWidth: .infinity, alignment: .leading)
        }
        .padding(.top, starts ? 12 : 6)
    }
}

struct DosiItemContent: View {
    let item: DosiItem
    let deferFooter: Bool
    let find: () -> Void
    let hold: () -> Void
    @Environment(DosiPlace.self) private var place
    @Environment(\.chatFindTarget) private var findTarget
    @Environment(\.lastDosiReply) private var lastReply
    @State private var quoting = false

    var body: some View {
        switch item.body {
        case let .text(text, live):
            VStack(alignment: .leading, spacing: 2) {
                AgentProse(text: text, live: live, writing: place.dosi.writing(item.id))
                    .contextMenu {
                        if !live {
                            Button { Pasteboard.copy(text) } label: { Text("Copy", bundle: .module) }
                            Button { quoting = true } label: { Text("Quote selection", bundle: .module) }
                            Button { place.dosi.ask(about: text) } label: { Text("Add to draft", bundle: .module) }
                            Divider()
                            if MessageReader.shared.reading == text {
                                Button { MessageReader.shared.stop() } label: { Text("Stop reading", bundle: .module) }
                            } else {
                                Button { MessageReader.shared.read(text) } label: { Text("Read aloud", bundle: .module) }
                            }
                            Divider()
                            Button(action: find) { Text("Find in chat", bundle: .module) }
                        }
                    }
                    .sheet(isPresented: $quoting) { ChatQuote(text: text, insert: quote) }
                if !live, !text.isEmpty, !deferFooter, lastReply == item.id {
                    MessageKeys(text: text, row: item.id, scope: "dosi", insertQuote: quote)
                }
            }
        case let .reasoning(text, live, seconds):
            ThinkingDisclosure(
                text: text, live: live, writing: live ? place.dosi.writing(item.id) : nil, seconds: seconds,
                reveal: findTarget == item.id, hold: hold,
            )
        case let .question(question):
            DosiQuestionView(item: item, question: question)
        case let .notice(notice):
            DosiNoticeView(notice: notice, currentHere: item.computer == nil && place.dosi.items.last?.id == item.id)
        case .person, .tool:
            EmptyView()
        }
    }

    private func quote(_ words: String) {
        place.dosi.ask(about: words.components(separatedBy: .newlines).map { "> " + $0 }.joined(separator: "\n") + "\n\n")
    }
}

struct LabeledDivider: View {
    @Environment(\.theme) private var theme
    let label: String

    var body: some View {
        HStack(spacing: 8) {
            Rectangle().fill(theme.colors.hairline.mix(with: theme.colors.ground, by: 0.55)).frame(height: 1)
            Text(label).font(mac: 10, ios: .caption2, design: .monospaced).tracking(0.4).foregroundStyle(theme.colors.inkFaint)
                .fixedSize()
            Rectangle().fill(theme.colors.hairline.mix(with: theme.colors.ground, by: 0.55)).frame(height: 1)
        }
        .controlHeight(16)
        .accessibilityElement(children: .combine)
    }
}
