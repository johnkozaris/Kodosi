import KodosiBridge
import SwiftUI

struct ChatCanvas {
    let canvas: KodosiBridge.Canvas?
    let open: ((CanvasShown) -> Void)?

    func action(for link: String) -> (() -> Void)? {
        guard let open, let shown = canvas?.opened(by: link) else { return nil }
        return { open(shown) }
    }
}

struct ChatSessionOpener {
    let open: (String) -> Void
}

public extension EnvironmentValues {
    @Entry var chatTileCount = 1
}

extension EnvironmentValues {
    @Entry var chatCanvas: ChatCanvas?
    @Entry var chatDraft: SessionChat?
    @Entry var chatFindHit: ChatFindHit?
    var chatFindTarget: String? { chatFindHit?.target }
    @Entry var chatFindQuery: String?
    @Entry var chatSessionOpener: ChatSessionOpener?
}

struct CanvasFileTitle: View {
    @Environment(\.theme) private var theme
    let name: String
    let available: Bool

    var body: some View {
        HStack(spacing: 6) {
            Image("KodosiMark", bundle: .module).renderingMode(.original).resizable().interpolation(.high).scaledToFit()
                .frame(width: 16, height: 16)
                .frame(width: 19, height: 19).raised(Radius.xs, fill: theme.colors.raised).accessibilityHidden(true)
            Text(verbatim: name).appTextStyle(.monoCaption).lineLimit(1).truncationMode(.middle)
            if available {
                Image(icon: .open).font(scaled: 10).accessibilityHidden(true)
            }
        }
        .controlHeight(26).touchTarget(Rectangle())
    }
}

struct ChatCanvasResult: View {
    @Environment(\.chatCanvas) private var canvas
    @Environment(\.theme) private var theme
    let key: String
    let name: String

    var body: some View {
        let item = canvas?.canvas?.items.first { $0.key == key && !$0.missing }
        Group {
            if let item, let open = canvas?.open {
                Button { open(.item(item)) } label: { CanvasFileTitle(name: name, available: true) }
                    .buttonStyle(.plain)
                    .accessibilityLabel(Text("Open \(name) on canvas", bundle: .module))
                    .accessibilityIdentifier("chat.canvas.file")
            } else {
                CanvasFileTitle(name: name, available: false)
            }
        }
        .foregroundStyle(theme.colors.inkMuted)
    }
}

struct ChatSources: View {
    @Environment(\.theme) private var theme
    @Environment(\.chatFindTarget) private var findTarget
    let rowId: String
    let sources: [ChatSource]
    let hold: () -> Void
    @State private var open = false

    var body: some View {
        VStack(alignment: .leading, spacing: 4) {
            Button {
                hold()
                open.toggle()
            } label: {
                HStack(spacing: 5) {
                    Image(icon: .link).font(mac: 10, ios: .caption, weight: .medium)
                    Text("\(sources.count) references", bundle: .module).appTextStyle(.footnote)
                    FoldChevron(open: open)
                }
                .foregroundStyle(theme.colors.inkFaint)
                .controlHeight(24).touchTarget(Rectangle())
            }
            .buttonStyle(.plain)
            .accessibilityValue(open ? Text("Expanded", bundle: .module) : Text("Collapsed", bundle: .module))
            if open {
                VStack(alignment: .leading, spacing: 2) {
                    ForEach(Array(sources.enumerated()), id: \.offset) { _, source in
                        sourceRow(source)
                    }
                }
                .padding(.leading, 11)
                .overlay(alignment: .leading) {
                    Rectangle().fill(theme.colors.hairline).frame(width: 1).padding(.leading, 4)
                }
                .transition(.opacity)
            }
        }
        .animation(theme.motion.snappy, value: open)
        .onChange(of: findTarget, initial: true) { _, target in
            if target == rowId {
                open = true
            }
        }
    }

    @ContentBuilder
    private func sourceRow(_ source: ChatSource) -> some View {
        let parsed = URL(string: source.url)
        let validWeb = parsed.map { ["https", "http"].contains($0.scheme?.lowercased()) && $0.host() != nil } ?? false
        let host = parsed?.host()?.replacing(/^www\./, with: "") ?? ""
        let label = source.label.isEmpty ? source.url : source.label
        let row = HStack(alignment: .firstTextBaseline, spacing: 8) {
            Text(verbatim: label).appTextStyle(.footnote).foregroundStyle(validWeb ? theme.colors.ink : theme.colors.inkMuted)
                .lineLimit(1).truncationMode(.tail)
            Spacer(minLength: 4)
            if !host.isEmpty {
                Text(verbatim: host).appTextStyle(.monoCaption).foregroundStyle(theme.colors.inkFaint).lineLimit(1)
            }
        }
        .padding(.vertical, 3)
        .touchTarget(Rectangle())
        if validWeb, let url = parsed {
            Link(destination: url) { row }
        } else {
            row
        }
    }
}

struct ChatFindHit: Equatable {
    let row: String
    let target: String
    var matchesLabel = false
    var filePath: String?

    @MainActor
    func matches(_ query: String, in chat: SessionChat) -> Bool {
        guard !matchesLabel, let writing = chat.writing(target) else { return true }
        return writing.text.localizedCaseInsensitiveContains(query)
    }
}

extension ChatRow {
    func findCandidates(_ query: String, streaming: Bool) -> [ChatFindHit] {
        let one = [ChatFindHit(row: id, target: id)]
        func contains(_ text: String) -> Bool {
            text.localizedCaseInsensitiveContains(query)
        }
        func trailHits(_ items: [ChatItem]) -> [ChatFindHit] {
            items.compactMap { item in
                switch item.body {
                case let .tool(tool):
                    if case let .change(files)? = tool.detail {
                        let found = files.first { file in
                            contains(file.path) || (file.display.map(contains) ?? false) || file.lines.contains { contains($0.text) }
                        }
                        guard found != nil || contains(tool.name) || contains(tool.target) else { return nil }
                        return ChatFindHit(row: id, target: item.id, filePath: found?.path)
                    }
                    if streaming, tool.liveText != nil {
                        let header = if case let .command(command, _, _)? = tool.detail {
                            command
                        } else {
                            ""
                        }
                        let label = contains(tool.name) || contains(tool.target) || contains(header)
                        return ChatFindHit(row: id, target: item.id, matchesLabel: label)
                    }
                    return tool.searchWords.contains(where: contains) ? ChatFindHit(row: id, target: item.id) : nil
                case let .reasoning(text, live):
                    return streaming && live || contains(text) ? ChatFindHit(row: id, target: item.id) : nil
                default:
                    return nil
                }
            }
        }
        switch kind {
        case let .person(said, _):
            let relayWords = said.relay.map { [$0.person, $0.agentLabel, $0.session, $0.project] } ?? []
            return contains(said.text) || said.files.contains { contains($0.name) } || relayWords.contains(where: contains) ? one : []
        case let .answer(text, live, _), let .plan(text, live, _):
            return streaming && live || contains(text) ? one : []
        case let .reasoning(text): return streaming || contains(text) ? one : []
        case let .pictures(_, text): return contains(text) ? one : []
        case let .work(items, _): return trailHits(items)
        case let .canvasFile(_, name): return contains(name) ? one : []
        case let .sources(values): return values.contains { contains($0.label) || contains($0.url) } ? one : []
        case let .note(.recap(text)): return contains(text) ? one : []
        case let .note(.failed(error, text)): return contains(error) || contains(text) ? one : []
        default: return []
        }
    }
}

private extension ChatTool {
    var searchWords: [String] {
        let fields: [String] = switch detail {
        case let .command(command, output, _): [command, output]
        case let .output(text), let .plan(text): [text]
        case let .question(questions, answers): questions.map(\.question) + answers
        case let .agent(name, _, doing, said, children): [name, doing?.target ?? "", said] + children.flatMap { [$0.name, $0.model, $0.text] }
        case let .mcp(call): [call.server, call.tool, call.input, call.output, call.error]
        case .change, nil: []
        }
        return [name, target] + fields
    }
}

struct ChatFindSelection: Equatable {
    let query: String
    let index: Int
    let hit: ChatFindHit

    init?(_ hits: [ChatFindHit], query: String, keeping previous: Self?, step: Int = 0) {
        guard !hits.isEmpty else { return nil }
        let position: Int
        if let previous, previous.query == query {
            let index = min(previous.index, hits.count - 1)
            position = hits[index].target == previous.hit.target ? index : hits.firstIndex { $0.target == previous.hit.target } ?? index
        } else {
            position = 0
        }
        self.query = query
        index = (position + step + hits.count) % hits.count
        hit = hits[index]
    }
}

struct ChatFindLine: PreferenceKey {
    static var defaultValue: Anchor<CGPoint>? { nil }

    static func reduce(value: inout Anchor<CGPoint>?, nextValue: () -> Anchor<CGPoint>?) {
        value = value ?? nextValue()
    }
}

/// Keeps the found line in the middle until the person scrolls. What is folded around it opens only after the first step.
///
/// A lazy list guesses the heights of the parts that it has not made, and guesses again after each step. So a place in points
/// does not hold there. A place inside a part does.
private struct ChatLineKeeper<Part: Hashable & Sendable>: ViewModifier {
    private struct Goal: Equatable {
        let token: String
        let anchor: CGFloat
    }

    let part: Part
    let token: String?
    @Binding var reached: String?
    @Binding var position: ScrollPosition

    func body(content: Content) -> some View {
        content.overlayPreferenceValue(ChatFindLine.self) { point in
            if let point, let token {
                GeometryReader { proxy in
                    if let viewport = proxy.bounds(of: .scrollView(axis: .vertical)) {
                        let more = proxy.size.height - viewport.height
                        let anchor = abs(more) < 1 ? 0 : (proxy[point].y - viewport.height / 2) / more
                        Color.clear.onChange(of: Goal(token: token, anchor: anchor), initial: true) {
                            guard reached != token || !position.isPositionedByUser else { return }
                            reached = token
                            position.scrollTo(id: part, anchor: UnitPoint(x: 0.5, y: anchor))
                        }
                    }
                }
                .allowsHitTesting(false)
            }
        }
    }
}

/// Goes to the part with the found line, which a lazy list may not have made yet. From where the list stands it does not
/// always get there. From its top it does.
private struct ChatPartFinder<Part: Hashable & Sendable>: ViewModifier {
    let part: Part?
    let token: String?
    @Binding var reached: String?
    @Binding var position: ScrollPosition

    func body(content: Content) -> some View {
        content.task(id: token) {
            guard let part, let token else {
                reached = nil
                return
            }
            for fromTop in [false, true] where reached != token {
                if fromTop {
                    position.scrollTo(edge: .top)
                    guard await (try? Task.sleep(for: .milliseconds(30))) != nil else { return }
                }
                position.scrollTo(id: part, anchor: .top)
                guard await (try? Task.sleep(for: .milliseconds(80))) != nil else { return }
            }
        }
    }
}

private struct ChatFindOutline: View {
    @Environment(\.theme) private var theme

    var body: some View {
        RoundedRectangle(cornerRadius: Radius.sm)
            .strokeBorder(theme.colors.accent, lineWidth: 1)
            .anchorPreference(key: ChatFindLine.self, value: .center) { $0 }
            .allowsHitTesting(false)
    }
}

extension View {
    func chatFindOutline(_ selected: Bool) -> some View {
        overlay {
            if selected { ChatFindOutline() }
        }
    }

    /// On the part of a lazy list with this ID. `token` names the search while the found line is in there.
    func keepsFoundLine(
        in part: some Hashable & Sendable, token: String?, reached: Binding<String?>, position: Binding<ScrollPosition>,
    ) -> some View {
        modifier(ChatLineKeeper(part: part, token: token, reached: reached, position: position))
    }

    /// On the list itself.
    func goesToFoundPart(
        _ part: (some Hashable & Sendable)?, token: String?, reached: Binding<String?>, position: Binding<ScrollPosition>,
    ) -> some View {
        modifier(ChatPartFinder(part: part, token: token, reached: reached, position: position))
    }
}

struct ChatFindText: View {
    @Environment(\.chatFindQuery) private var query
    @Environment(\.theme) private var theme
    let words: AttributedString

    private struct Match: TextAttribute {}

    var body: some View {
        if let query, let range = words.range(of: query, options: .caseInsensitive, locale: .current) {
            marked(range)
                .overlayPreferenceValue(Text.LayoutKey.self) { layouts in
                    if let text = layouts.first, let line = text.layout.first(where: { $0.contains { $0[Match.self] != nil } }) {
                        GeometryReader { proxy in
                            let middle = proxy[text.origin].y + line.typographicBounds.rect.midY
                            Color.clear.anchorPreference(key: ChatFindLine.self, value: .point(CGPoint(x: 0, y: middle))) { $0 }
                        }
                        .allowsHitTesting(false)
                    }
                }
        } else {
            Text(words)
        }
    }

    private func marked(_ range: Range<AttributedString.Index>) -> Text {
        let before = Text(AttributedString(words[..<range.lowerBound]))
        let after = Text(AttributedString(words[range.upperBound...]))
        var found = AttributedString(words[range])
        found.backgroundColor = theme.colors.accentSoft
        let match = Text(found).customAttribute(Match())
        let throughMatch = Text("\(before)\(match)")
        return Text("\(throughMatch)\(after)")
    }
}

struct ChatFindBar: View {
    @Environment(\.theme) private var theme
    @Binding var query: String
    let hits: [ChatFindHit]
    @Binding var selection: ChatFindSelection?
    let close: () -> Void
    @FocusState private var focused: Bool

    private func move(_ step: Int) {
        selection = ChatFindSelection(hits, query: query, keeping: selection, step: step)
    }

    var body: some View {
        let current = ChatFindSelection(hits, query: query, keeping: selection)
        HStack(spacing: 5) {
            Image(icon: .search).foregroundStyle(theme.colors.inkMuted)
            TextField(text: $query) { Text("Find in chat", bundle: .module) }
                .textFieldStyle(.plain).focused($focused)
                .onSubmit { move(1) }.accessibilityIdentifier("chat.find.query")
            if !query.isEmpty {
                Text(verbatim: "\((current?.index ?? -1) + 1)/\(hits.count)").appTextStyle(.monoCaption)
            }
            IconButton(title: "Previous", bundle: .module, symbol: .arrowUp, identifier: "chat.find.previous", size: 24) { move(-1) }
                .disabled(hits.count < 2)
            IconButton(title: "Next", bundle: .module, symbol: .arrowDown, identifier: "chat.find.next", size: 24) { move(1) }
                .disabled(hits.count < 2)
            IconButton(title: "Close", bundle: .module, symbol: .close, identifier: "chat.find.close", size: 24, action: close)
        }
        .appTextStyle(.footnote).padding(6).well(Radius.md).padding(.horizontal, 10)
        .onChange(of: current, initial: true) { _, next in
            if let next, next != selection {
                selection = next
            }
        }
        .onKeyPress(.escape) { close(); return .handled }
        .task { focused = true }
    }
}
