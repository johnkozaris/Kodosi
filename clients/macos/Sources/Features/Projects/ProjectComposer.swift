import KodosiBridge
import KodosiDesign
import SwiftUI

struct ProjectComposer: View {
    @Environment(AppDependencies.self) private var deps
    @Environment(\.theme) private var theme
    let projectId: String
    @Bindable var state: ProjectViewState
    let targets: [ProjectMention]
    @State private var mentions = MentionSearch()
    @State private var focused = false
    @State private var focusRequest = ComposerTextField.FocusRequest()

    private var focus: MessageFocus {
        MessageFocus($focused, request: $focusRequest)
    }

    var body: some View {
        let found = mentions.found(in: state.message, focused: focused, targets: targets)
        VStack(spacing: 6) {
            if state.returnedPost != nil {
                ProjectPostRecovery(state: state)
            } else if let failure = state.failure ?? state.readFailure {
                CautionNote(message: failure, identifier: "project.failure") {
                    state.failure = nil
                    state.readFailure = nil
                }
                .transition(AnyTransition.rise)
            }
            if !found.isEmpty {
                ProjectMentionSuggestions(suggestions: found, highlighted: mentions.current(in: found), identifier: "project.mention") {
                    mentions.pick($0, in: &state.message)
                    focus.take()
                }
            }
            HStack(alignment: .bottom, spacing: 4) {
                IconButton(title: "Mention someone or a session", symbol: .at, identifier: "project.message.mention", size: 30) {
                    mentions.start(in: &state.message)
                    focus.take()
                    focused = true
                }
                MessageField(
                    String(localized: "Message the project"), text: $state.message, mentions: $mentions, targets: { targets }, focus: focus,
                    lines: 6, identifier: "project.message.input", submit: send,
                )
                .padding(.vertical, 7)
                SendKey(enabled: state.canPost, working: state.sending, action: send)
                    .accessibilityLabel(Text("Send message")).accessibilityIdentifier("project.message.send")
                    .animation(theme.motion.snappy, value: state.canPost)
            }
            .composerField(focused: focused)
        }
        .padding(.horizontal, 10).padding(.bottom, 10).padding(.top, 4)
        .keepsKeys(.project, words: state.message, focused: focused, restore: focus.take)
        .animation(theme.motion.snappy, value: found)
        .animation(theme.motion.hover, value: focused)
        .animation(theme.motion.spring, value: state.failure ?? state.readFailure)
    }

    private func send() {
        guard state.canPost else { return }
        mentions.reset()
        deps.projects.post(in: projectId)
    }
}
