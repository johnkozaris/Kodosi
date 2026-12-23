import Combine
import CoreText
import Foundation
import GhosttyTerminal
import KodosiKit
import Observation
import Synchronization
#if os(iOS)
    import UIKit
#endif

private extension TerminalViewport {
    init(_ grid: TerminalGridMetrics) {
        self.init(
            columns: grid.columns, rows: grid.rows,
            cellWidthPixels: grid.cellWidthPixels, cellHeightPixels: grid.cellHeightPixels,
        )
    }
}

#if os(iOS)
    @MainActor
    @Observable
    public final class TerminalCursor {
        public internal(set) var row: ClosedRange<CGFloat>?
        public internal(set) var screenRevision: UInt64 = 0
    }
#endif

@MainActor
public final class TerminalRendererSession: ObservableObject {
    public nonisolated var nativeSurfaceGeneration: UInt64 {
        backend.surfaceGeneration
    }

    #if os(iOS)
        @Published public private(set) var rowMetrics: TerminalRowMetrics?
        public let cursor = TerminalCursor()
    #endif

    public var pasteFiles: ((TerminalFiles) -> Void)?
    public var pastePicture: ((Data) -> Void)?
    private let backend: InMemoryTerminalSession
    private let allowsInput: @Sendable () -> Bool
    let viewState: TerminalViewState

    public init(
        allowsInput: @escaping @Sendable () -> Bool,
        write: @escaping @Sendable (Data) -> Void,
        resize: @escaping @Sendable (TerminalViewport, UInt64) -> Void,
        onSurfaceAttached: @escaping @MainActor @Sendable () -> Void = {},
    ) {
        Self.configureDebugLoggingIfRequested()
        self.allowsInput = allowsInput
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
        let configuration = TerminalSurfaceOptions(session: backend)
        viewState = TerminalViewState(
            controller: TerminalController.shared,
            configuration: configuration,
        )
        viewState.onSurfaceAttached = onSurfaceAttached
        #if os(iOS)
            viewState.$surfaceSize
                .map { size in
                    size.map {
                        TerminalRowMetrics(rows: $0.rows, heightPixels: $0.heightPixels, cellHeightPixels: $0.cellHeightPixels)
                    }
                }
                .removeDuplicates()
                .assign(to: &$rowMetrics)
        #endif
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

        private var expiry: Task<Void, Never>?

        public var onLeftViewEvicted: (@MainActor () -> Void)?
        private let mountedViews = NSHashTable<TerminalRendererHostedView>.weakObjects()
        private nonisolated let wordsAreNew = Atomic<Bool>(false)
        private var reads = false

        public var hasLiveView: Bool {
            mountedViews.anyObject != nil || leftView != nil
        }

        var isDetached: Bool {
            mountedViews.anyObject == nil
        }

        func mountView(_ view: TerminalRendererHostedView) {
            mountedViews.add(view)
        }

        func unmountView(_ view: TerminalRendererHostedView) {
            mountedViews.remove(view)
        }

        /// Someone else works in the terminal now. The keyboard comes back when the person clicks in it.
        public func giveUpKeyboard() {
            for view in mountedViews.allObjects {
                view.giveUpKeyboard()
            }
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

    private var leftView: TerminalRendererHostedView?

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
        weak var inputView: TerminalRendererHostedView?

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
        objectWillChange.send()
        viewState.configuration = TerminalSurfaceOptions(
            session: backend,
            fontSize: style.ghosttyFontSize,
            terminalConfiguration: Self.makeConfiguration(style: style),
            scrollbackLimitBytes: style.scrollback.bytes,
        )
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
        guard ProcessInfo.processInfo.environment["KODOSI_TERMINAL_DEBUG"] == "1" else {
            return
        }
        TerminalDebugLog.sink = { message in
            let line = Data("\(message)\n".utf8)
            try? FileHandle.standardError.write(contentsOf: line)
        }
        TerminalDebugLog.enable([.lifecycle, .metrics])
    }

    private nonisolated static let hostManagedPolicyOverrides: [(key: String, value: String)] = [
        ("clipboard-read", "allow"),
        ("clipboard-write", "allow"),
        ("image-storage-limit", String(KODOSI_TERMINAL_IMAGE_STORAGE_MAX_BYTES)),
    ]

    private static func hasFontFamily(_ family: String) -> Bool {
        let descriptor = CTFontDescriptorCreateWithAttributes([kCTFontFamilyNameAttribute: family] as CFDictionary)
        let matches = CTFontDescriptorCreateMatchingFontDescriptors(descriptor, nil) as? [CTFontDescriptor] ?? []
        return !matches.isEmpty
    }

    private static func resolvedFontFamily(_ requested: String) -> String? {
        if hasFontFamily(requested) {
            return requested
        }
        if requested == "JetBrains Mono" {
            return hasFontFamily("Kodosi NF Mono") ? "Kodosi NF Mono" : nil
        }
        return requested
    }

    private static func makeConfiguration(style: TerminalStyle) -> TerminalConfiguration {
        let palette = style.palette
        return TerminalConfiguration {
            if let family = resolvedFontFamily(style.fontFamily) {
                $0.withFontFamily(family)
            }
            switch style.cursorStyle {
            case .block:
                $0.withCursorStyle(.block)
            case .bar:
                $0.withCursorStyle(.bar)
            case .underline:
                $0.withCursorStyle(.underline)
            }
            $0.withCursorStyleBlink(style.cursorBlink)
            $0.withWindowPaddingX(style.paddingX)
            $0.withWindowPaddingY(style.paddingY)
            for override in hostManagedPolicyOverrides {
                $0.withCustom(override.key, override.value)
            }
            #if os(macOS)
                $0.withCustom("mouse-hide-while-typing", "true")
            #endif
            $0.withCustom(
                "adjust-cell-height",
                "\(style.lineHeightAdjustment)%",
            )
            $0.withBackground(palette.background)
            $0.withForeground(palette.foreground)
            $0.withCursorColor(palette.cursor)
            $0.withSelectionBackground(palette.selectionBackground)
            $0.withSelectionForeground(palette.selectionForeground)
            for (index, color) in palette.ansiColors.enumerated() {
                $0.withPalette(index, color: color)
            }
            $0.withMinimumContrast(style.minimumContrast)
        }
    }
}
