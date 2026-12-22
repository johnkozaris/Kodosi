import KodosiBridge
import SwiftUI

public struct DosiInput: View {
    @Environment(DosiPlace.self) private var place
    @State private var mentions = MentionSearch()
    private let prompt: String
    @Binding private var text: String
    private let focus: MessageFocus
    private let enabled: Bool
    private let submit: () -> Void
    private let cancel: () -> Bool

    public init(
        _ prompt: String, text: Binding<String>, focus: MessageFocus, enabled: Bool, submit: @escaping () -> Void,
        cancel: @escaping () -> Bool = { false },
    ) {
        self.prompt = prompt
        _text = text
        self.focus = focus
        self.enabled = enabled
        self.submit = submit
        self.cancel = cancel
    }

    #if os(macOS)
        private static let lines = 8
    #else
        private static let lines = 6
    #endif

    private var sessions: [ProjectMention] {
        place.sessions().compactMap { session in
            guard !session.hidden, session.status == .running, session.agent.isAgent else { return nil }
            return ProjectMention(id: session.id, name: session.name, detail: session.hostLabel, kind: .terminal(session.agent))
        }
    }

    public var body: some View {
        let found = mentions.found(in: text, focused: focus.isFocused, targets: sessions)
        ComposerStack(spacing: 3) {
            if !found.isEmpty {
                ProjectMentionSuggestions(suggestions: found, highlighted: mentions.current(in: found), identifier: "dosi.mention") {
                    mentions.pick($0, in: &text)
                    focus.take()
                }
            }
            MessageField(
                prompt, text: $text, mentions: $mentions, targets: { sessions }, focus: focus, lines: Self.lines, enabled: enabled,
                identifier: "dosi.input", submit: submit, cancel: cancel,
            )
            .padding(.vertical, 7)
        }
    }
}
