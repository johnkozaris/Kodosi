#if os(macOS)
    import Foundation
    import GhosttyTerminal
    @testable import KodosiTerminal
    import Synchronization
    import Testing

    private final class LockedByteRecorder: Sendable {
        private let storage = Mutex<[Data]>([])

        var values: [Data] {
            storage.withLock { $0 }
        }

        func append(_ value: Data) {
            storage.withLock { $0.append(value) }
        }
    }

    @MainActor
    @Test func `read only renderer suppresses backend writes`() {
        let writes = LockedByteRecorder()
        let allowed = Mutex(false)
        let session = TerminalRendererSession(
            allowsInput: { allowed.withLock { $0 } },
            write: { writes.append($0) },
            resize: { _, _ in },
        )

        session.viewState.configuration.session.sendInput(Data("blocked".utf8))
        #expect(writes.values.isEmpty)

        allowed.withLock { $0 = true }
        session.viewState.configuration.session.sendInput(Data("allowed".utf8))
        #expect(writes.values == [Data("allowed".utf8)])
    }

    @Test func `any scrollback setting keeps the terminal within its memory bound, in whole pages`() {
        let page = 512 * 1024
        let bound = 256 * 1024 * 1024
        for lines in [-5, 0, 1, 5000, 10000, 200_000, Int.max] {
            let bytes = TerminalScrollbackBudget(lines: lines).bytes
            #expect((2 * page ... bound).contains(bytes), "\(lines)")
            #expect(bytes % page == 0, "\(lines)")
        }
        #expect(TerminalScrollbackBudget(lines: 10000).bytes >= 10000 * 2400)
        #expect(TerminalScrollbackBudget(lines: .max).bytes == bound)
    }
#endif
