import Foundation
@testable import KodosiBridge
import KodosiKit
@testable import KodosiTerminalSessions
import Testing

struct TerminalInputTests {
    @Test func `typing goes only to the screen that the person sees`() {
        let line = TerminalConnection(TerminalSubscription(to: "s1"), send: { _ in Int32(KODOSI_FFI_OK) }, failed: { _ in })
        let (view, second) = (UUID(), UUID())
        line.allowInput(true, by: view)
        #expect(!line.takesInput)
        #expect(line.attach(1) == .connect && line.attach(2) == .refresh)
        #expect(!line.restored(1) && !line.takesInput)
        #expect(line.restored(2) && line.takesInput)
        line.allowInput(true, by: second)
        line.allowInput(false, by: view)
        #expect(line.takesInput)
        line.allowInput(false, by: second)
        #expect(!line.takesInput)
        line.allowInput(true, by: view)
        #expect(line.takesInput && line.attach(3) == .refresh && !line.takesInput)
        line.close()
        #expect(!line.restored(3) && !line.takesInput)
    }

    @Test func `a late refusal cannot end the subscription that replaced it or one that the runtime took`() {
        let terminals = TerminalSubscriptions()
        func add() -> TerminalSubscription {
            let subscription = TerminalSubscription(to: "terminal")
            terminals.add(subscription, TerminalReceiver { _ in } control: { _ in } checkpoint: { _, _, _, _ in 0 } refused: { _ in })
            return subscription
        }
        let first = add()
        let second = add()
        #expect(terminals.refuse(first) == nil && terminals[second] != nil)
        terminals.accept(second)
        #expect(terminals.refuse(second) == nil && terminals[second] != nil)
        let third = add()
        #expect(terminals.refuse(third) != nil && terminals[third] == nil)
    }
}
