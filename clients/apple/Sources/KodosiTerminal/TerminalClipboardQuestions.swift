@MainActor
final class TerminalClipboardQuestion {
    private var reply: (@MainActor (Bool) -> Void)?
    var dismiss: (() -> Void)?

    init(_ reply: @escaping @MainActor (Bool) -> Void) {
        self.reply = reply
    }

    func answer(_ allowed: Bool) {
        let reply = reply
        self.reply = nil
        dismiss = nil
        reply?(allowed)
    }

    func cancel() {
        let dismiss = dismiss
        answer(false)
        dismiss?()
    }
}

extension TerminalRendererHostedView {
    func configureClipboard(sessionName: String, ask: Bool) {
        guard allowsInput else { return disconnectClipboard() }
        delegateProxy.clipboardReadRequested = { [weak self, weak owner] answer in
            guard let self, let owner, self.owner === owner, allowsInput, clipboardQuestion == nil else { return answer(false) }
            guard ask else { return answer(true) }
            let question = TerminalClipboardQuestion { [weak self, weak owner] allowed in
                self?.clipboardQuestion = nil
                answer(allowed && owner != nil && self?.owner === owner && self?.allowsInput == true)
            }
            clipboardQuestion = question
            presentClipboardQuestion(sessionName: sessionName, question: question)
        }
    }

    func disconnectClipboard() {
        delegateProxy.clipboardReadRequested = nil
        let question = clipboardQuestion
        clipboardQuestion = nil
        question?.cancel()
    }
}
