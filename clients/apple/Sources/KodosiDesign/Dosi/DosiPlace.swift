import KodosiBridge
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
        self.send = send
        self.canSend = canSend
        self.openSettings = openSettings
    }

    /// What a step showed opens on the canvas while it is there. A web page whose browser is gone opens as a link.
    func open(_ tool: DosiTool, of computer: String?) {
        if let (session, item) = dosi.canvas(showing: tool, on: computer) {
            show(session, item)
        } else if let target = tool.target {
            open(target)
        }
    }
}

extension EnvironmentValues {
    @Entry var dosiComputer: String?
    @Entry var lastDosiReply: String?
}
