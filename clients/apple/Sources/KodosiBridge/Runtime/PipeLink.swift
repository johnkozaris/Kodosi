import Foundation
import KodosiKit
import Synchronization

/// A pipe to one thing of a session: a file, the browser, the screen or the chat. It opens again when it breaks.
public final class PipeLink: Sendable {
    public enum News: Equatable, Sendable {
        case open
        case lost(String?)
        /// The pipe is gone: its session left the list, or the link failed to renew.
        case closed(failed: Bool)
    }

    private struct State {
        var pipe: String?
        /// Frames go both ways.
        var isOpen = false
        var onFrame: @Sendable (Data) -> Void = { _ in }
        var onNews: @Sendable (News) -> Void = { _ in }
        weak var video: any VideoReceiver?

        @discardableResult
        mutating func close() -> String? {
            let previous = pipe
            pipe = nil
            isOpen = false
            return previous
        }

        mutating func prepare() -> String {
            close()
            let opening = UUIDv7.generate()
            pipe = opening
            return opening
        }
    }

    /// A pipe has a little over two seconds to come and go.
    private static let tries = 9

    let commands: CommandSink
    let account: CommandSink.Account
    let session: String
    private let key: String
    private let videoPipes: VideoPipes?
    private let state = Mutex(State())

    init(commands: CommandSink, session: String, key: String, videoPipes: VideoPipes? = nil) {
        self.commands = commands
        account = commands.account
        self.session = session
        self.key = key
        self.videoPipes = videoPipes
    }

    public var pipe: String? {
        state.withLock { $0.pipe }
    }

    /// The pipe, once something can go through it.
    var readyPipe: String? {
        state.withLock { $0.isOpen ? $0.pipe : nil }
    }

    public var onFrame: @Sendable (Data) -> Void {
        get { state.withLock { $0.onFrame } }
        set { state.withLock { $0.onFrame = newValue } }
    }

    public var onNews: @Sendable (News) -> Void {
        get { state.withLock { $0.onNews } }
        set { state.withLock { $0.onNews = newValue } }
    }

    /// What the pictures and sounds of the pipe go to.
    var video: any VideoReceiver? {
        get { state.withLock { $0.video } }
        set { state.withLock { $0.video = newValue } }
    }

    func restartVideo() {
        if let pipe {
            videoPipes?.restart(pipe)
        }
    }

    @MainActor
    public func open() async throws {
        let (earlier, opening) = state.withLock { state in
            (state.pipe, state.prepare())
        }
        if let earlier {
            retire(earlier)
        }
        do {
            try await register(opening)
        } catch {
            guard forget(opening) else { return }
            retire(opening)
            throw error
        }
    }

    /// Sends a whole frame. A `motion` can stay behind when the runtime is busy, because the next one says more.
    @discardableResult
    public func send(_ frame: Data, motion: Bool = false) -> Bool {
        var broken: (String, String)?
        let sent = state.withLock { state in
            guard let pipe = state.pipe, state.isOpen else { return false }
            let result = commands.post(frame: frame, to: pipe, for: account)
            if CommandSink.didAcceptSynchronously(result) { return true }
            // Without this frame the two ends no longer agree.
            if !(motion && result == Int32(KODOSI_FFI_BUSY)) { broken = (pipe, state.prepare()) }
            return false
        }
        if let (pipe, replacement) = broken {
            reopen(pipe, as: replacement)
        }
        return sent
    }

    public func close() {
        guard let pipe = state.withLock({ $0.close() }) else { return }
        retire(pipe)
    }

    @discardableResult
    private func retire(_ pipe: String) -> Task<Void, Never> {
        videoPipes?.unwatch(pipe)
        return Task.immediate { @MainActor [commands, account] in
            _ = try? await Busy.retry(Self.tries) { try commands.give("pipe.close", ["pipe": .string(pipe)], for: account) }
        }
    }

    func renewAfterLoss() {
        let renewed = state.withLock { state in state.pipe.map { ($0, state.prepare()) } }
        if let (old, replacement) = renewed {
            reopen(old, as: replacement)
        }
    }

    func receive(_ event: RuntimeEvent, of pipe: String) {
        let heard: (news: News, onNews: @Sendable (News) -> Void)? = state.withLock { state in
            guard state.pipe == pipe else { return nil }
            switch event.type {
            case "pipe.opened":
                state.isOpen = true
                return (.open, state.onNews)
            case "pipe.lost":
                state.isOpen = false
                return (.lost(event.string("message")), state.onNews)
            case "pipe.closed":
                state.close()
                return (.closed(failed: false), state.onNews)
            default:
                return nil
            }
        }
        guard let heard else { return }
        if case .closed = heard.news {
            videoPipes?.unwatch(pipe)
        }
        heard.onNews(heard.news)
    }

    @MainActor
    private func register(_ pipe: String) async throws {
        try await Busy.retry(Self.tries) {
            guard self.pipe == pipe else { return }
            guard account == commands.account else { throw RuntimeError.accountChanged }
            _ = try await commands.request("pipe.open", [
                "sessionId": .string(session), "pipe": .string(pipe), "key": .string(key),
            ])
            if self.pipe == pipe, let video {
                videoPipes?.watch(pipe, by: video)
            }
        }
    }

    private func reopen(_ old: String, as pipe: String) {
        let closing = retire(old)
        Task { @MainActor [weak self] in
            guard let self, self.pipe == pipe else { return }
            onNews(.lost(nil))
            await closing.value
            guard self.pipe == pipe else { return }
            do {
                try await register(pipe)
            } catch {
                guard forget(pipe) else { return }
                videoPipes?.unwatch(pipe)
                onNews(.closed(failed: true))
            }
        }
    }

    private func forget(_ pipe: String) -> Bool {
        state.withLock { state in
            guard state.pipe == pipe else { return false }
            state.close()
            return true
        }
    }
}
