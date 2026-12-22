import Foundation
@testable import KodosiBridge
@testable import KodosiTerminalSessions
import Synchronization
import Testing

@Test func `a late connect result cannot remove a replacement or fail an accepted subscription`() {
    let registry = TerminalSubscriptionRegistry()
    let failures = Mutex<[String]>([])
    func install(_ generation: UInt64) {
        let connection = TerminalSubscriptionRegistry.Connection(
            subscriptionId: "view", subscriptionGeneration: generation,
            onData: { _ in }, onControl: { _ in }, onCheckpoint: { _, _, _, _ in 0 },
            onConnectionFailure: { message in failures.withLock { $0.append(message) } },
        )
        #expect(registry.install(connection, sessionId: "terminal"))
    }
    func complete(_ generation: UInt64, _ failure: String?) {
        registry.complete(sessionId: "terminal", subscriptionId: "view", subscriptionGeneration: generation, failure: failure)
    }

    install(1)
    install(2)
    complete(1, "stale")
    complete(2, nil)
    complete(2, "late")
    #expect(registry.contains(sessionId: "terminal", subscriptionId: "view", subscriptionGeneration: 2))
    install(3)
    complete(3, "offline")
    complete(3, "again")
    #expect(failures.withLock { $0 } == ["offline"])
    #expect(!registry.contains(sessionId: "terminal", subscriptionId: "view", subscriptionGeneration: 3))
}

@Test func `only a checkpoint for the attached surface admits input`() {
    let token = TerminalConnectionToken()
    let first = UUID()
    let second = UUID()
    token.setInputAllowed(true, by: first)
    #expect(!token.canSendInput)
    #expect(token.attach(1) == .connect)
    #expect(token.attach(2) == .refresh)
    #expect(!token.restored(1))
    #expect(!token.canSendInput)
    #expect(token.restored(2))
    #expect(token.canSendInput)
    let visit = token.inputVisit
    token.setInputAllowed(true, by: second)
    token.setInputAllowed(false, by: first)
    #expect(token.inputVisit == visit)
    token.setInputAllowed(false, by: second)
    #expect(!token.canSendInput)
    token.setInputAllowed(true, by: first)
    #expect(token.inputVisit != nil && token.inputVisit != visit)
    #expect(token.attach(3) == .refresh)
    #expect(!token.canSendInput)
    token.deactivate()
    #expect(!token.restored(3))
    #expect(!token.canSendInput)
}
