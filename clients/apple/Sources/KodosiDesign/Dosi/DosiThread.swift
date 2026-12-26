import KodosiBridge
import SwiftUI

private extension DosiItem {
    var isPerson: Bool {
        if case .person = body { true } else { false }
    }

    var isReply: Bool {
        if case .text = body { true } else { false }
    }
}

public struct DosiThread: View {
    @Environment(DosiPlace.self) private var place
    @Environment(\.theme) private var theme
    @Environment(\.onScreen) private var onScreen
    let listening: Bool
    @Binding var finding: Bool
    @State private var query = ""
    @State private var match: FindSelection?
    @State private var following = true
    @State private var position = ScrollPosition(edge: .bottom)
    /// The search whose found line has come into sight.
    @State private var reached: String?
    @State private var thinking = false

    private static let row = AnyTransition.asymmetric(
        insertion: .opacity.combined(with: .offset(y: 8)).combined(with: .scale(scale: 0.97, anchor: .bottom)),
        removal: .opacity.combined(with: .offset(y: -12)),
    )

    public init(listening: Bool, finding: Binding<Bool>) {
        self.listening = listening
        _finding = finding
    }

    private var welcome: Bool {
        place.dosi.items.isEmpty && place.dosi.snapshot != nil
    }

    /// What Dosi says next begins a turn of its own.
    private var starts: Bool {
        place.dosi.items.last?.isPerson ?? true
    }

    public var body: some View {
        let items = place.dosi.items
        let rows = DosiRow.visible(in: place.dosi)
        let hits = finding && !query.isEmpty ? rows.flatMap { $0.matches(query, in: onScreen ? place.dosi : nil) } : []
        let hit = FindSelection(hits, query: query, keeping: match)?.hit
        let found = hit.map { "\($0.row):\($0.target):\(query)" }
        VStack(spacing: 0) {
            if finding {
                FindBar(query: $query, hits: hits, selection: $match, close: { finding = false })
            }
            SteadyScrollView(page: welcome ? .center : .bottom) {
                VStack(spacing: 0) {
                    if welcome {
                        DosiWelcome(listening: listening).transition(.opacity)
                    }
                    lines(rows, hit: hit, found: found)
                }
                .animation(theme.motion.fade, value: welcome)
            }
            .environment(\.findHit, hit)
            .environment(\.lastDosiReply, items.last(where: \.isReply)?.id)
            .showsMessageWords()
            .environment(\.messageBox, place.dosi)
            .followsEnd($following, position: $position, holding: $finding)
            .onChange(of: found) {
                if found != nil { following = false } else { reached = nil }
            }
            .onChange(of: items.last(where: \.isPerson)?.id) { before, next in
                if next != nil, before != nil, following, !finding { position.scrollTo(edge: .bottom) }
            }
            .scrollDismissesKeyboard(.interactively)
            .task(id: place.dosi.status.pending) { await showThinking() }
            .onChange(of: place.dosi.snapshot?.conversation?.id) { following = true }
            .overlay(alignment: .bottom) {
                ZStack {
                    if !following, !items.isEmpty {
                        LatestKey {
                            following = true
                            withAnimation(theme.motion.soft) { position.scrollTo(edge: .bottom) }
                        }
                    }
                }
                .animation(theme.motion.spring, value: following)
            }
        }
    }

    private func lines(_ rows: [DosiRow], hit: FindHit?, found: String?) -> some View {
        let live = place.dosi.status.turn
        // The keys of these replies stand in a line of their own below them.
        let withFooter = Set(rows.compactMap { row -> String? in
            if case let .footer(_, itemId) = row.kind { itemId } else { nil }
        })
        return VStack(alignment: .leading, spacing: 0) {
            // Each row is a part of its own, so earlier ones that come in above change none of them.
            ConversationPage(parts: ConversationPart.parts(rows) { _ in true }, following: following && !finding, position: $position,
                             found: hit?.row, arrives: Self.row)
            {
                if place.dosi.earlier {
                    EarlierKey(loading: place.dosi.loadingEarlier, identifier: "dosi.earlier", action: showEarlier).padding(.bottom, 4)
                }
            } content: { part in
                ForEach(part.rows) { row in
                    DosiRowView(row: row, live: live, deferFooter: withFooter.contains(row.id),
                                find: { finding = true }, hold: { following = false })
                        .equatable()
                        .environment(\.findQuery, hit?.row == row.id ? query : nil)
                        .foundOutline(hit?.row == row.id)
                }
                .keepsFoundLine(in: part.id, token: part.id == hit?.row ? found : nil, reached: $reached, position: $position)
            }
            if thinking, place.dosi.status.pending, !welcome {
                DosiTurnRow(turn: "", starts: starts, live: "") { DosiThinking() }
                    .transition(.asymmetric(insertion: Self.row, removal: .opacity))
            }
            if place.dosi.status.workingOn != nil {
                DosiAway(line: place.dosi.status.line).padding(.top, 12).transition(AnyTransition.rise)
            }
        }
        .padding(.horizontal, 14).padding(.top, welcome ? 0 : 10).padding(.bottom, welcome ? 0 : 8)
        .animation(theme.motion.spring, value: rows.last?.id)
        .animation(theme.motion.spring, value: place.dosi.status.pending)
    }

    private func showEarlier() {
        following = false
        Task { _ = try? await place.dosi.loadEarlier() }
    }

    /// An answer that comes at once needs no sign that Dosi thinks.
    private func showThinking() async {
        guard place.dosi.status.pending else {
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
}

private struct DosiThinking: View {
    var body: some View {
        WorkingLabel(text: Text("thinking", bundle: .module))
            .padding(.leading, 14).controlHeight(18)
            .accessibilityIdentifier("dosi.thinking")
    }
}
