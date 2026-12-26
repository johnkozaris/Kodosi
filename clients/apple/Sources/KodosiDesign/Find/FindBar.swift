import SwiftUI

struct FindHit: Equatable {
    let row: String
    let target: String
    var matchesLabel = false
    var filePath: String?
    /// The words stand in the note that a message is about, which opens for them.
    var inNote = false
}

struct FindSelection: Equatable {
    let query: String
    let index: Int
    let hit: FindHit

    init?(_ hits: [FindHit], query: String, keeping previous: Self?, step: Int = 0) {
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

extension EnvironmentValues {
    @Entry var findHit: FindHit?
    var findTarget: String? { findHit?.target }
}

struct FindBar: View {
    @Environment(\.theme) private var theme
    @Binding var query: String
    let hits: [FindHit]
    @Binding var selection: FindSelection?
    let close: () -> Void
    @FocusState private var focused: Bool

    private func move(_ step: Int) {
        selection = FindSelection(hits, query: query, keeping: selection, step: step)
    }

    var body: some View {
        let current = FindSelection(hits, query: query, keeping: selection)
        HStack(spacing: 5) {
            Image(icon: .search).foregroundStyle(theme.colors.inkMuted)
            TextField(text: $query) { Text("Find in chat", bundle: .module) }
                .textFieldStyle(.plain).startsFocused($focused)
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
    }
}
