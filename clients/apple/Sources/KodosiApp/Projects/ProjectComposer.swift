import KodosiBridge
import KodosiDesign
import SwiftUI

struct ProjectComposer: View {
    #if os(iOS)
        private static let key: CGFloat = 34
    #else
        private static let key: CGFloat = 30
    #endif

    @Environment(AppCore.self) private var app
    @Environment(\.theme) private var theme
    @Environment(\.verticalSizeClass) private var height
    let projectId: String
    let targets: [ProjectMention]
    @State private var mentions = MentionSearch()
    @BoxFocus private var focus

    var body: some View {
        @Bindable var state = app.projects.view(projectId)
        let found = mentions.found(in: state.message, focused: focus.isFocused, targets: targets)
        let problem = state.failure ?? state.readFailure
        let compact = height == .compact && focus.isFocused
        VStack(spacing: 8) {
            if !compact, let problem {
                CautionNote(message: problem, lines: 3, identifier: "project.failure") {
                    state.failure = nil
                    state.readFailure = nil
                } actions: {
                    if state.failure != nil {
                        Button("Try again", action: send)
                            .buttonStyle(.kodosi(.tinted, size: .small))
                            .accessibilityIdentifier("project.message.retry")
                    }
                }
                .transition(AnyTransition.rise)
            }
            ComposerStack {
                if !found.isEmpty {
                    ProjectMentionSuggestions(suggestions: found, highlighted: mentions.current(in: found), identifier: "project.mention") {
                        mentions.pick($0, in: &state.message)
                        focus.take()
                    }
                }
                HStack(alignment: .bottom, spacing: 4) {
                    IconButton(title: "Mention someone or a session", symbol: .at, identifier: "project.message.mention", size: Self.key) {
                        mentions.start(in: &state.message)
                        focus.take()
                    }
                    MessageField(
                        String(localized: "Message the project"), text: $state.message, mentions: $mentions, targets: { targets }, focus: focus,
                        lines: 6, identifier: "project.message.input", submit: send,
                    )
                    .padding(.vertical, 7)
                    if compact, problem != nil {
                        IconButton(title: "Hide keyboard", symbol: .hideKeyboard, identifier: "project.message.hide", size: Self.key, action: focus.leave)
                    }
                    SendKey(enabled: state.canPost, working: state.sending, size: Self.key, action: send)
                        .accessibilityLabel(Text("Send message")).accessibilityIdentifier("project.message.send")
                        .animation(theme.motion.snappy, value: state.canPost)
                }
                .composerField(focused: focus.isFocused)
            }
        }
        .padding(.horizontal, 10).padding(.top, 4).padding(.bottom, 10)
        .frame(maxWidth: 760).frame(maxWidth: .infinity)
        #if os(macOS)
            .keepsKeys(.project, words: state.message, focused: focus.isFocused, restore: focus.take)
        #else
            .onChange(of: height == .compact && problem != nil) { _, needsRoom in
                if needsRoom { focus.leave() }
            }
            .sensoryFeedback(.impact(weight: .light), trigger: state.sent)
        #endif
            .animation(theme.motion.snappy, value: found)
            .animation(theme.motion.hover, value: focus.isFocused)
            .animation(theme.motion.spring, value: problem)
    }

    private func send() {
        guard app.projects.view(projectId).canPost else { return }
        mentions.reset()
        app.projects.post(in: projectId)
    }
}
