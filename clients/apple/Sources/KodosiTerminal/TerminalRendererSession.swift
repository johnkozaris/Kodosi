import Foundation
import GhosttyTerminal
import KodosiKit
import Observation
import Synchronization
#if os(iOS)
    import UIKit
#endif

#if os(iOS)
    @MainActor
    @Observable
    public final class TerminalCursor {
        public internal(set) var row: ClosedRange<CGFloat>?
        public internal(set) var screenRevision: UInt64 = 0
    }
#endif

@MainActor
@Observable
public final class TerminalRendererSession {
    public nonisolated var nativeSurfaceGeneration: UInt64 {
        backend.surfaceGeneration
    }

    #if os(iOS)
        public private(set) var rowMetrics: TerminalRowMetrics?
        public let cursor = TerminalCursor()
    #endif

    /// How the terminal looks and what it shows, for its view.
    private(set) var options: TerminalSurfaceOptions
    @ObservationIgnored public var pasteFiles: ((TerminalFiles) -> Void)?
    @ObservationIgnored public var pastePicture: ((Data) -> Void)?
    let surfaceAttached: @MainActor @Sendable () -> Void
    private let backend: InMemoryTerminalSession
    private let allowsInput: @Sendable () -> Bool

    public init(
        allowsInput: @escaping @Sendable () -> Bool,
        write: @escaping @Sendable (Data) -> Void,
        resize: @escaping @Sendable (TerminalViewport, UInt64) -> Void,
        onSurfaceAttached: @escaping @MainActor @Sendable () -> Void = {},
    ) {
        Self.configureDebugLoggingIfRequested()
        self.allowsInput = allowsInput
        surfaceAttached = onSurfaceAttached
        let backend = InMemoryTerminalSession(
            write: { data in
                guard allowsInput() else { return }
                write(data)
            },
            resize: { viewport, generation in
                resize(TerminalViewport(viewport), generation)
            },
        )
        self.backend = backend
        options = TerminalSurfaceOptions(session: backend)
    }

    func resized(_ size: TerminalGridMetrics) {
        #if os(iOS)
            let metrics = TerminalRowMetrics(rows: size.rows, heightPixels: size.heightPixels, cellHeightPixels: size.cellHeightPixels)
            if rowMetrics != metrics { rowMetrics = metrics }
        #endif
        wordsChanged()
    }

    public var currentViewport: TerminalViewport? {
        backend.viewport.map(TerminalViewport.init)
    }

    #if os(macOS)
        /// The terminals whose view is away, the first to go in front. They come back at once, unless the memory is needed.
        private static var away: [TerminalRendererSession] = []
        private static let memoryPressure = {
            let source = DispatchSource.makeMemoryPressureSource(eventMask: [.warning, .critical], queue: .main)
            source.setEventHandler {
                MainActor.assumeIsolated { away.forEach { $0.evictLeftView() } }
            }
            source.resume()
            return source
        }()

        @ObservationIgnored private var expiry: Task<Void, Never>?

        @ObservationIgnored public var onLeftViewEvicted: (@MainActor () -> Void)?
        let mountedViews = NSHashTable<TerminalRendererHostedView>.weakObjects()
        private nonisolated let wordsAreNew = Atomic<Bool>(false)
        @ObservationIgnored private var reads = false

        public var hasLiveView: Bool {
            mountedViews.anyObject != nil || leftView != nil
        }

        var isDetached: Bool {
            mountedViews.anyObject == nil
        }

        func mount(_ view: TerminalRendererHostedView) {
            mountedViews.add(view)
        }

        func unmount(_ view: TerminalRendererHostedView) {
            mountedViews.remove(view)
        }

        func evictLeftView() {
            guard let view = takeLeftView() else { return }
            view.tearDownSurface()
            if !hasLiveView {
                onLeftViewEvicted?()
            }
        }

        func notifySurfaceEvicted() {
            guard !hasLiveView else { return }
            onLeftViewEvicted?()
        }
    #endif

    @ObservationIgnored private var leftView: TerminalRendererHostedView?

    func takeLeftView() -> TerminalRendererHostedView? {
        #if os(macOS)
            Self.away.removeAll { $0 === self }
            expiry?.cancel()
        #endif
        defer { leftView = nil }
        return leftView
    }

    func keep(_ view: TerminalRendererHostedView) {
        releaseLeftView()
        leftView = view
        #if os(macOS)
            _ = Self.memoryPressure
            Self.away.append(self)
            if Self.away.count > 4 { Self.away[0].evictLeftView() }
            expiry = Task { [weak self] in
                try? await Task.sleep(for: .seconds(900))
                if !Task.isCancelled { self?.evictLeftView() }
            }
        #endif
    }

    #if os(iOS)
        @ObservationIgnored private weak var inputView: TerminalRendererHostedView?

        func mount(_ view: TerminalRendererHostedView) {
            inputView = view
        }

        func unmount(_ view: TerminalRendererHostedView) {
            if inputView === view { inputView = nil }
        }

        @discardableResult
        public func sendKeyPress(_ usage: UIKeyboardHIDUsage, modifiers: UIKeyModifierFlags = []) -> Bool {
            guard allowsInput(), let inputView else { return false }
            inputView.sendKeyPress(usage, modifiers: modifiers)
            return true
        }

        public func typeText(_ text: String) {
            if allowsInput() { inputView?.insertText(text) }
        }

        @discardableResult
        public func pasteText(_ text: String) -> Bool {
            guard allowsInput(), let inputView else { return false }
            return inputView.pasteText(text)
        }
    #endif

    public func releaseLeftView() {
        takeLeftView()?.tearDownSurface()
    }

    public nonisolated func readViewportText(fromRow row: UInt16 = 0) -> String? {
        backend.readViewportText(fromRow: row)
    }

    /// Tells a screen reader about new words. The terminal draws them a moment after it gets them, so this looks for them
    /// for up to two seconds.
    nonisolated func wordsChanged() {
        #if os(macOS)
            guard ScreenReader.runs.load(ordering: .relaxed), !wordsAreNew.exchange(true, ordering: .relaxed) else { return }
            Task { @MainActor [weak self] in await self?.readAgain() }
        #endif
    }

    #if os(macOS)
        private func readAgain() async {
            guard !reads else { return }
            reads = true
            var looks = 0
            while looks < 40, !isDetached {
                try? await Task.sleep(for: .milliseconds(50))
                looks = wordsAreNew.exchange(false, ordering: .relaxed) ? 1 : looks + 1
                if mountedViews.allObjects.map({ $0.refreshAccessibilityViewport() }).contains(true) { break }
            }
            wordsAreNew.store(false, ordering: .relaxed)
            reads = false
        }
    #endif

    public func setStyle(_ style: TerminalStyle) {
        options = TerminalSurfaceOptions(session: backend, configuration: style.configuration)
    }

    @discardableResult
    public nonisolated func receive(_ data: Data) -> Bool {
        guard backend.receive(data) else { return false }
        wordsChanged()
        return true
    }

    @discardableResult
    public nonisolated func applyHostResize(_ viewport: TerminalViewport) -> Bool {
        guard backend.applyHostResize(TerminalGridMetrics(
            columns: viewport.columns,
            rows: viewport.rows,
            cellWidthPixels: viewport.cellWidthPixels,
            cellHeightPixels: viewport.cellHeightPixels,
        )) else { return false }
        wordsChanged()
        return true
    }

    @discardableResult
    public nonisolated func restoreCheckpointSynchronously(_ snapshot: Span<UInt8>, console: Bool) -> UInt64? {
        guard let generation = backend.restoreCheckpointSynchronously(
            snapshot, console: console, maximumBytes: Int(KODOSI_TERMINAL_SNAPSHOT_MAX_BYTES),
        ) else { return nil }
        wordsChanged()
        return generation
    }

    private static func configureDebugLoggingIfRequested() {
        guard ProcessInfo.processInfo.environment["KODOSI_TERMINAL_DEBUG"] == "1" else { return }
        TerminalDebugLog.enable { line in
            try? FileHandle.standardError.write(contentsOf: Data("\(line)\n".utf8))
        }
    }
}
