import Foundation
import KodosiBridge
import KodosiTerminal
import Observation

/// The terminals that the app shows, one for each session. A terminal starts when a view first asks for it.
@MainActor
@Observable
public final class LiveTerminals {
    private struct Entry {
        let incarnation: String
        let canResize: Bool
        let look: TerminalLook
    }

    private var terminals: [String: LiveTerminal] = [:]
    @ObservationIgnored private var catalog: [String: Entry] = [:]
    @ObservationIgnored private let runtime: RuntimeHandle
    @ObservationIgnored private let commands: CommandSink
    /// Asks the engine for the colors, which a test does not have.
    @ObservationIgnored var style: @MainActor (TerminalLook) -> TerminalStyle
    @ObservationIgnored private let beep: @MainActor () -> Void

    public init(
        runtime: RuntimeHandle, commands: CommandSink, style: @escaping @MainActor (TerminalLook) -> TerminalStyle,
        beep: @escaping @MainActor () -> Void = {},
    ) {
        self.runtime = runtime
        self.commands = commands
        self.style = style
        self.beep = beep
    }

    public subscript(_ session: String) -> LiveTerminal? {
        terminals[session]
    }

    public func terminal(of session: String) -> LiveTerminal {
        if let shown = terminals[session] {
            return shown
        }
        let entry = catalog[session]
        let terminal = LiveTerminal(
            session: session, incarnation: entry?.incarnation ?? "", canResize: entry?.canResize == true, style: style(entry?.look ?? .dark),
            runtime: runtime, commands: commands, beep: beep,
        )
        #if os(macOS)
            terminal.renderer.onLeftViewEvicted = { [weak self, weak terminal] in
                guard let self, let terminal, terminals[session] === terminal, !terminal.renderer.hasLiveView else { return }
                release(session)
            }
        #endif
        terminals[session] = terminal
        return terminal
    }

    /// Starts the terminal again, after a problem that the person saw.
    public func restart(_ session: String) {
        let before = terminals[session]
        release(session)
        let next = terminal(of: session)
        next.inputError = before?.inputError
        next.file = before?.file
    }

    public func release(_ session: String) {
        terminals.removeValue(forKey: session)?.close()
    }

    public func reconcile(with sessions: [RuntimeSession]) {
        let before = catalog
        catalog = Dictionary(uniqueKeysWithValues: sessions.lazy.filter { $0.connectionState != .blocked }.map {
            ($0.id, Entry(incarnation: $0.incarnationId, canResize: $0.canControl, look: $0.terminalLook))
        })
        for (session, terminal) in terminals {
            guard let entry = catalog[session], entry.incarnation == terminal.incarnation else {
                release(session)
                continue
            }
            guard terminal.connection.isOpen else {
                restart(session)
                continue
            }
            if entry.look != before[session]?.look {
                terminal.renderer.setStyle(style(entry.look))
            }
            terminal.canResize = entry.canResize
        }
    }

    public func restyle() {
        for (session, terminal) in terminals {
            terminal.renderer.setStyle(style(catalog[session]?.look ?? .dark))
        }
    }

    public var viewportOnScreen: TerminalViewport? {
        terminals.values.lazy.compactMap(\.renderer.currentViewport).first
    }

    public func receiveFile(_ event: RuntimeEvent) throws {
        try event.string("sessionId").flatMap { terminals[$0] }?.follow(file: event)
    }
}
