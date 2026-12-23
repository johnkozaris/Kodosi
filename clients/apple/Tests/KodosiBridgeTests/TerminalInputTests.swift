import Foundation
@testable import KodosiBridge
import KodosiKit
@testable import KodosiTerminalSessions
import Synchronization
import Testing

@Suite(.timeLimit(.minutes(1)))
struct TerminalInputTests {
    private let view = UUID()

    private func line(
        limit: Int = 1 << 20, failed: @escaping @Sendable (TerminalInputFailure) -> Void = { _ in Issue.record("Typing must not fail") },
        send: @escaping @Sendable (Data) -> Int32,
    ) -> TerminalConnection {
        let line = TerminalConnection(TerminalSubscription(to: "s1"), limit: limit, busyDelay: .zero, send: send, failed: failed)
        #expect(line.attach(1) == .connect && line.restored(1))
        line.allowInput(true, by: view)
        return line
    }

    @Test(arguments: [1, TerminalConnection.chunkBytes - 1, TerminalConnection.chunkBytes + 1])
    func `typing arrives once and in order, also when the runtime is busy`(size: Int) async {
        let (chunks, sent) = AsyncStream<Data>.makeStream()
        let refused = Mutex(false)
        let line = line { data in
            guard refused.withLock({ refused in defer { refused.toggle() }; return refused }) else { return Int32(KODOSI_FFI_BUSY) }
            sent.yield(data)
            return Int32(KODOSI_FFI_OK)
        }
        var expected = Data()
        for index in 0 ..< 6 {
            let piece = Data(repeating: UInt8(index), count: size)
            expected.append(piece)
            line.type(piece)
        }
        var received = Data()
        for await chunk in chunks {
            #expect(chunk.count <= max(size, TerminalConnection.chunkBytes))
            received.append(chunk)
            if received.count >= expected.count { break }
        }
        #expect(received == expected)
    }

    @Test func `a Return behind refused text cannot run a part of a command`() async {
        let (chunks, sent) = AsyncStream<Data>.makeStream()
        let typed = Mutex<TerminalConnection?>(nil)
        let line = line { failure in
            #expect(failure == .rejected(code: Int32(KODOSI_FFI_STALE_SUBSCRIPTION)))
            typed.withLock { $0 }?.type(Data("next".utf8))
        } send: { data in
            guard data == Data("text".utf8) else {
                sent.yield(data)
                return Int32(KODOSI_FFI_OK)
            }
            typed.withLock { $0 }?.type(Data([13]))
            return Int32(KODOSI_FFI_STALE_SUBSCRIPTION)
        }
        typed.withLock { $0 = line }
        line.type(Data("text".utf8))
        var received = chunks.makeAsyncIterator()
        #expect(await received.next() == Data("next".utf8))
    }

    @Test func `typing goes only to the screen that the person sees`() {
        let line = TerminalConnection(TerminalSubscription(to: "s1"), send: { _ in Int32(KODOSI_FFI_OK) }, failed: { _ in })
        let second = UUID()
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

    @Test func `what was typed before a view left is not sent when it comes back`() async {
        let (chunks, sent) = AsyncStream<Data>.makeStream()
        let typed = Mutex<TerminalConnection?>(nil)
        let line = line { [view] data in
            guard data == Data("before".utf8) else {
                sent.yield(data)
                return Int32(KODOSI_FFI_OK)
            }
            let line = typed.withLock { $0 }
            line?.type(Data("also before".utf8))
            line?.allowInput(false, by: view)
            line?.allowInput(true, by: view)
            line?.type(Data("after".utf8))
            return Int32(KODOSI_FFI_BUSY)
        }
        typed.withLock { $0 = line }
        line.type(Data("before".utf8))
        var received = chunks.makeAsyncIterator()
        #expect(await received.next() == Data("after".utf8))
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
