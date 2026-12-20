@MainActor
final class TerminalClipboardQuestions {
    private var waiting: [@MainActor (Bool) -> Void] = []

    var hasPending: Bool { !waiting.isEmpty }

    func ask(_ answer: @escaping @MainActor (Bool) -> Void) -> Bool {
        waiting.append(answer)
        return waiting.count == 1
    }

    func answer(_ allowed: Bool) {
        let answers = waiting
        waiting = []
        for answer in answers {
            answer(allowed)
        }
    }
}

extension TerminalRendererHostedView {
    func configureClipboard(sessionName: String, ask: Bool) {
        guard allowsInput else { return disconnectClipboard() }
        delegateProxy.clipboardReadRequested = { [weak self] answer in
            guard let self, allowsInput else { return answer(false) }
            guard ask else { return answer(true) }
            guard clipboardQuestions.ask(answer) else { return }
            presentClipboardQuestion(sessionName: sessionName, questions: clipboardQuestions)
        }
    }

    func disconnectClipboard() {
        delegateProxy.clipboardReadRequested = nil
        // A sheet that outlives this attachment must not grant a later request.
        guard clipboardQuestions.hasPending else { return }
        let pending = clipboardQuestions
        clipboardQuestions = TerminalClipboardQuestions()
        pending.answer(false)
    }
}
