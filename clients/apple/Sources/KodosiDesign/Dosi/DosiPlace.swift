import KodosiBridge
import KodosiLinks
import Observation
import SwiftUI

@MainActor
@Observable
public final class DosiPlace {
    public let dosi: DosiStore
    let terminal: (String) -> RuntimeSession?
    let project: (String) -> ProjectEntry?
    let sessions: () -> [RuntimeSession]
    let projects: () -> [ProjectEntry]
    let open: (DosiTarget) -> Void
    let show: (RuntimeSession, CanvasShown) -> Void
    let links: (RuntimeSession) -> SessionLinks?
    let send: (String) -> Void
    let canSend: () -> Bool
    let openSettings: (() -> Void)?

    public init(
        dosi: DosiStore,
        terminal: @escaping (String) -> RuntimeSession?,
        project: @escaping (String) -> ProjectEntry?,
        sessions: @escaping () -> [RuntimeSession],
        projects: @escaping () -> [ProjectEntry],
        open: @escaping (DosiTarget) -> Void,
        show: @escaping (RuntimeSession, CanvasShown) -> Void,
        links: @escaping (RuntimeSession) -> SessionLinks?,
        send: @escaping (String) -> Void,
        canSend: @escaping () -> Bool,
        openSettings: (() -> Void)? = nil,
    ) {
        self.dosi = dosi
        self.terminal = terminal
        self.project = project
        self.sessions = sessions
        self.projects = projects
        self.open = open
        self.show = show
        self.links = links
        self.send = send
        self.canSend = canSend
        self.openSettings = openSettings
    }

    /// What a step showed opens on the canvas while it is there. A web page whose browser is gone opens as a link.
    func open(_ item: DosiItem) {
        if let (session, shown) = dosi.canvas(showing: item) {
            show(session, shown)
        } else if case let .tool(tool) = item.body, let target = tool.target {
            open(target)
        }
    }

    /// A link of a line leads to the computer of that line, and a file there to Dosi's canvas on it.
    func follow(_ link: URL, in row: DosiRow) {
        let canvas = dosi.canvases.first { $0.id == row.canvas }
        (canvas.flatMap(links) ?? SessionLinks(otherComputer: row.computer)).follow(link.written, from: .terminal)
    }
}

extension EnvironmentValues {
    @Entry var lastDosiReply: String?
}
