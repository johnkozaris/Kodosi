import Foundation
import KodosiBridge
import KodosiKit
import KodosiTerminal
import Observation

/// How far a file has come on its way to the session's computer.
public struct TerminalFile: Equatable, Sendable {
    public let name: String
    public let sent: UInt64
    public let total: UInt64
    public let arrived: Bool

    public var fraction: Double {
        total == 0 ? 0 : min(1, Double(sent) / Double(total))
    }
}

/// A terminal that the app shows: its renderer, its line to the runtime, and what the person needs to know about it. It
/// belongs to one run of the session. After a problem, a new one takes its place.
@MainActor
@Observable
public final class LiveTerminal {
    public enum State: Equatable, Sendable {
        case connecting
        case rendered
        case closed(String?)
        case failed(String)
    }

    /// What happened on another thread, in its order.
    private enum News: Sendable {
        case attached
        case fits(TerminalViewport, surface: UInt64)
        case restored(surface: UInt64, columns: UInt16, rows: UInt16)
        case resized(TerminalViewport)
        case control(TerminalControl)
        case notTyped(TerminalInputFailure)
        case lost(String)
    }

    private struct Fit: Equatable {
        let viewport: TerminalViewport
        let surface: UInt64
    }

    @ObservationIgnored public let renderer: TerminalRendererSession
    @ObservationIgnored public let connection: TerminalConnection
    @ObservationIgnored let incarnation: String
    public let reflow = TerminalReflow()
    public internal(set) var state = State.connecting
    /// Why the terminal does not have the size of this view.
    public private(set) var sizeNote: String?
    public var inputError: String?
    public internal(set) var file: TerminalFile?

    @ObservationIgnored let commands: CommandSink
    @ObservationIgnored private let runtime: RuntimeHandle
    @ObservationIgnored private let beep: () -> Void
    @ObservationIgnored private let news: AsyncStream<News>.Continuation
    @ObservationIgnored private var following: Task<Void, Never>?
    /// The size that the runtime was asked for and has not refused.
    @ObservationIgnored private var asked: (request: String, fit: Fit)?
    @ObservationIgnored private var settling: Task<Void, Never>?
    @ObservationIgnored var canResize: Bool {
        didSet {
            guard canResize != oldValue else { return }
            settling?.cancel()
            reflow.cancel()
            takeSize()
        }
    }

    /// The views of this terminal that have the keyboard.
    @ObservationIgnored private var focused: Set<UUID> = []
    @ObservationIgnored private var focusRequest: (id: String, returning: Bool)?
    /// The keyboard came back by itself, so the size of the view does not count more than another person's.
    @ObservationIgnored private var focusReturns = false
    @ObservationIgnored private var focusRefused = false
    /// The runtime gave the terminal to someone else, until the person works in it again.
    @ObservationIgnored private var focusLost = false

    var session: String {
        connection.subscription.session
    }

    init(
        session: String, incarnation: String, canResize: Bool, style: TerminalStyle,
        runtime: RuntimeHandle, commands: CommandSink, beep: @escaping () -> Void,
    ) {
        let (stream, news) = AsyncStream<News>.makeStream()
        let subscription = TerminalSubscription(to: session)
        let connection = TerminalConnection(subscription) { typed in
            runtime.type(typed, in: subscription, incarnation: incarnation)
        } failed: { failure in
            news.yield(.notTyped(failure))
        }
        self.connection = connection
        self.incarnation = incarnation
        self.canResize = canResize
        self.runtime = runtime
        self.commands = commands
        self.beep = beep
        self.news = news
        renderer = TerminalRendererSession(
            allowsInput: { connection.takesInput },
            write: { connection.type($0) },
            resize: { viewport, surface in news.yield(.fits(viewport, surface: surface)) },
            onSurfaceAttached: { news.yield(.attached) },
        )
        renderer.pasteFiles = { [weak self] in self?.paste(files: $0) }
        renderer.pastePicture = { [weak self] in self?.paste(picture: $0) }
        renderer.setStyle(style)
        following = Task(name: "Terminal \(session)") { [weak self] in
            for await event in stream {
                self?.receive(event)
            }
        }
    }

    func close() {
        following?.cancel()
        settling?.cancel()
        reflow.cancel()
        for view in focused {
            unfocus(by: view)
        }
        connection.close()
        renderer.releaseLeftView()
        runtime.disconnectTerminal(connection.subscription)
    }

    private func receive(_ news: News) {
        switch news {
        case .attached:
            attach()
        case let .fits(viewport, surface):
            fit(viewport, on: surface)
        case let .restored(surface, columns, rows):
            guard renderer.nativeSurfaceGeneration == surface, connection.restored(surface) else { return }
            reflow.received(columns: columns, rows: rows)
            state = .rendered
            settling?.cancel()
            if let viewport = renderer.currentViewport { ask(Fit(viewport: viewport, surface: surface)) }
        case let .resized(viewport):
            reflow.received(columns: viewport.columns, rows: viewport.rows)
            if sizeNote != nil, let mine = renderer.currentViewport, mine.columns == viewport.columns, mine.rows == viewport.rows {
                sizeNote = nil
            }
        case let .control(control):
            receive(control)
        case let .notTyped(failure):
            inputError = failure.words
        case let .lost(words):
            runtime.disconnectTerminal(connection.subscription)
            state = .failed(words)
        }
    }

    func receive(_ control: TerminalControl) {
        switch control {
        case let .closed(reason):
            connection.close()
            state = .closed(reason)
        case let .resize(request, accepted, reason):
            guard asked?.request == request else { return }
            if accepted {
                sizeNote = nil
            } else {
                asked = nil
                reflow.cancel()
                sizeNote = reason ?? sizeNote
            }
        case let .focus(request, accepted):
            focusAnswered(request, accepted: accepted)
        case .bell:
            beep()
        case .size, .other:
            break
        }
    }
}

private extension LiveTerminal {
    func attach() {
        switch connection.attach(renderer.nativeSurfaceGeneration) {
        case .connect:
            runtime.connectTerminal(connection.subscription, receiver())
        case .refresh:
            settling?.cancel()
            reflow.cancel()
            asked = nil
            sizeNote = nil
            state = .connecting
            runtime.refreshTerminal(connection.subscription)
        case nil:
            break
        }
    }

    func receiver() -> TerminalReceiver {
        let (connection, news) = (connection, news)
        let behind = String(localized: "This session fell behind. Try again.", bundle: .module)
        let unreadable = String(localized: "Kodosi could not read this session's data. Try again to reconnect.", bundle: .module)
        @Sendable func lose(_ words: String) {
            if connection.close() { news.yield(.lost(words)) }
        }
        return TerminalReceiver { [weak renderer] data in
            if connection.isOpen, renderer?.receive(data) == false { lose(behind) }
        } control: { [weak renderer] data in
            guard connection.isOpen else { return }
            switch try? JSONDecoder().decode(TerminalControl.self, from: data) {
            case let .size(viewport):
                // The output after it already has this size.
                guard renderer?.applyHostResize(viewport) != false else { return lose(behind) }
                news.yield(.resized(viewport))
            case let control?:
                news.yield(.control(control))
            case nil:
                lose(unreadable)
            }
        } checkpoint: { [weak renderer] snapshot, console, columns, rows in
            guard connection.isOpen, let surface = renderer?.restoreCheckpointSynchronously(snapshot, console: console)
            else { return Int32(KODOSI_FFI_TERMINAL_CHECKPOINT_REJECTED) }
            news.yield(.restored(surface: surface, columns: columns, rows: rows))
            return Int32(KODOSI_FFI_OK)
        } refused: { words in
            lose(words)
        }
    }

    func fit(_ viewport: TerminalViewport, on surface: UInt64) {
        guard state == .rendered, surface != 0, renderer.nativeSurfaceGeneration == surface else { return }
        settling?.cancel()
        settling = Task { [weak self] in
            try? await Task.sleep(for: .milliseconds(25))
            if !Task.isCancelled { self?.ask(Fit(viewport: viewport, surface: surface)) }
        }
    }

    private func ask(_ fit: Fit) {
        let viewport = fit.viewport
        guard canResize, connection.isOpen, renderer.nativeSurfaceGeneration == fit.surface, asked?.fit != fit,
              viewport.columns > 0, viewport.rows > 0, viewport.cellWidthPixels > 0, viewport.cellHeightPixels > 0 else { return }
        let request = UUIDv7.generate()
        let subscription = connection.subscription
        let sent = commands.send("session.resize", [
            "sessionId": .string(session), "requestId": .string(request), "expectedRuntimeIncarnationId": .string(incarnation),
            "subscriptionId": .string(subscription.id), "subscriptionGeneration": .uint(subscription.generation),
            "surfaceGeneration": .uint(fit.surface), "cols": .uint(UInt64(viewport.columns)), "rows": .uint(UInt64(viewport.rows)),
            "widthPixels": .uint(UInt64(viewport.columns) * UInt64(viewport.cellWidthPixels)),
            "heightPixels": .uint(UInt64(viewport.rows) * UInt64(viewport.cellHeightPixels)),
            "cellWidthPixels": .uint(UInt64(viewport.cellWidthPixels)), "cellHeightPixels": .uint(UInt64(viewport.cellHeightPixels)),
        ])
        guard CommandSink.didAcceptSynchronously(sent) else { return }
        asked = (request, fit)
        #if os(macOS)
            reflow.requested(columns: viewport.columns, rows: viewport.rows)
        #endif
    }
}

public extension LiveTerminal {
    /// Asks for the size of this view again, after another one took it.
    func takeSize() {
        asked = nil
        if let viewport = renderer.currentViewport { fit(viewport, on: renderer.nativeSurfaceGeneration) }
    }

    /// A view of this terminal has the keyboard. `returning` says that it came back without the person doing anything here.
    func focus(by view: UUID, returning: Bool = false) {
        guard connection.isOpen, !returning || !focusLost else { return }
        focusLost = false
        let first = focused.isEmpty
        focused.insert(view)
        guard first else { return }
        focusReturns = returning
        focusRefused = false
        askFocus()
    }

    /// The person works in this terminal now.
    func act() {
        guard !focused.isEmpty else { return }
        focusReturns = false
        if focusRequest == nil { askFocus() }
    }

    func unfocus(by view: UUID) {
        guard focused.remove(view) != nil, focused.isEmpty else { return }
        focusRequest = nil
        sendFocus("session.blur", request: UUIDv7.generate())
    }

    private func askFocus() {
        let request = UUIDv7.generate()
        focusRequest = (request, focusReturns)
        if !sendFocus("session.focus", request: request, returning: focusReturns) { loseFocus() }
    }

    @discardableResult
    private func sendFocus(_ command: String, request: String, returning: Bool = false) -> Bool {
        let subscription = connection.subscription
        return CommandSink.didAcceptSynchronously(commands.send(command, [
            "sessionId": .string(session), "subscriptionId": .string(subscription.id), "subscriptionGeneration": .uint(subscription.generation),
            "requestId": .string(request), "expectedRuntimeIncarnationId": .string(incarnation), "returning": returning ? true : nil,
        ]))
    }

    private func focusAnswered(_ request: String, accepted: Bool) {
        guard let asked = focusRequest, asked.id == request else { return }
        focusRequest = nil
        if accepted {
            focusRefused = false
            if asked.returning, !focusReturns { askFocus() }
        } else if focusRefused {
            loseFocus()
        } else {
            focusRefused = true
            askFocus()
        }
    }

    private func loseFocus() {
        focused = []
        focusRequest = nil
        focusLost = true
        #if os(macOS)
            renderer.giveUpKeyboard()
        #endif
    }
}
