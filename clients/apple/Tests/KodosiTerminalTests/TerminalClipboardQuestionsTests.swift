import CoreGraphics
import Foundation
@testable import KodosiTerminal
import Testing

@MainActor
@Test func `a clipboard read waits for the person's answer and forwards it`() throws {
    let proxy = TerminalRendererDelegateProxy()
    for allowed in [false, true] {
        var decide: (@MainActor (Bool) -> Void)?
        var answers: [Bool] = []
        proxy.clipboardReadRequested = { decide = $0 }
        proxy.terminalDidRequestClipboardRead { answers.append($0) }
        #expect(answers.isEmpty)
        let reply = try #require(decide)
        reply(allowed)
        #expect(answers == [allowed])
    }
}

@MainActor
@Test func `a pending clipboard prompt cannot authorize a second read or a replacement session`() {
    let view = TerminalRendererHostedView(frame: .zero)
    let first = TerminalRendererSession(allowsInput: { true }, write: { _ in }, resize: { _, _ in })
    let second = TerminalRendererSession(allowsInput: { true }, write: { _ in }, resize: { _, _ in })
    view.owner = first
    view.configureClipboard(sessionName: "First", ask: false)
    let firstRead = view.delegateProxy.clipboardReadRequested
    var answers: [Bool] = []
    let earlier = TerminalClipboardQuestion { answers.append($0) }
    view.clipboardQuestion = earlier
    view.delegateProxy.terminalDidRequestClipboardRead { answers.append($0) }
    view.disconnectClipboard()
    view.owner = second
    view.configureClipboard(sessionName: "Second", ask: false)
    earlier.answer(true)
    firstRead? { answers.append($0) }
    view.delegateProxy.terminalDidRequestClipboardRead { answers.append($0) }
    #expect(answers == [false, false, false, true])
}

#if os(macOS)
    @MainActor
    @Test func `read only view consumes paste and cannot request clipboard access`() {
        let view = TerminalRendererHostedView(frame: .zero)
        view.allowsInput = false
        #expect(view.tryToPerform(NSSelectorFromString("paste:"), with: nil))
        var answers: [Bool] = []
        let earlier = TerminalClipboardQuestion { answers.append($0) }
        view.clipboardQuestion = earlier
        view.configureClipboard(sessionName: "Read only", ask: false)
        view.delegateProxy.terminalDidRequestClipboardRead { answers.append($0) }
        view.disconnectClipboard()
        view.delegateProxy.terminalDidRequestClipboardRead { answers.append($0) }
        earlier.answer(true)
        #expect(answers == [false, false, false])
    }
#endif
