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

#endif
