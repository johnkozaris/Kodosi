import CoreGraphics
import Foundation
@testable import KodosiTerminal
import Testing

@MainActor
@Test func `a pending clipboard prompt cannot authorize a second read or a replacement session`() {
    let view = TerminalRendererHostedView(frame: .zero)
    let sessions = (0 ..< 2).map { _ in TerminalRendererSession(allowsInput: { true }, write: { _ in }, resize: { _, _ in }) }
    view.asksBeforeClipboardRead = false
    view.show(sessions[0], options: sessions[0].options, allowsInput: true, visible: false)
    var answers: [Bool] = []
    let earlier = TerminalClipboardQuestion { answers.append($0) }
    view.clipboardQuestion = earlier
    view.terminalDidRequestClipboardRead { answers.append($0) }
    view.show(sessions[1], options: sessions[1].options, allowsInput: true, visible: false)
    earlier.answer(true)
    view.terminalDidRequestClipboardRead { answers.append($0) }
    #expect(answers == [false, false, true])
}

#if os(macOS)
    @MainActor
    @Test func `read only view consumes paste and cannot request clipboard access`() {
        let view = TerminalRendererHostedView(frame: .zero)
        let session = TerminalRendererSession(allowsInput: { true }, write: { _ in }, resize: { _, _ in })
        view.asksBeforeClipboardRead = false
        view.show(session, options: session.options, allowsInput: true, visible: false)
        var answers: [Bool] = []
        let earlier = TerminalClipboardQuestion { answers.append($0) }
        view.clipboardQuestion = earlier
        view.show(session, options: session.options, allowsInput: false, visible: false)
        #expect(view.tryToPerform(NSSelectorFromString("paste:"), with: nil))
        view.terminalDidRequestClipboardRead { answers.append($0) }
        earlier.answer(true)
        #expect(answers == [false, false])
    }
#endif
