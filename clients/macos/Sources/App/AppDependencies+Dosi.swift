import Foundation
import KodosiBridge
import KodosiDesign

extension AppDependencies {
    func touch(by item: DosiItem) {
        guard case let .tool(tool) = item.body, let target = tool.target, target.kind == .terminal,
              let session = terminal(named: target.value) else { return }
        if dosiTouched.insert(item.id).inserted {
            if dosiTouched.count > 512 {
                dosiTouched = [item.id]
            }
            dosiTouches[session.id] = DosiTouch(count: (dosiTouches[session.id]?.count ?? 0) + 1, item: item.id, tool: tool)
        } else if dosiTouches[session.id]?.item == item.id {
            dosiTouches[session.id]?.tool = tool
        }
    }

    func openDosi() {
        if dosi.status.state == .unavailable {
            workbench.showDosiSettings()
        } else {
            workbench.askDosi()
        }
    }

    func toggleDosi() {
        if dosi.status.state == .unavailable {
            workbench.showDosiSettings()
        } else {
            workbench.toggleDosi()
        }
    }

    /// Dosi listens to a call, not one of the sessions.
    var callForDosi: Bool {
        listener.busy && listener.target == nil
    }

    func dictateToDosi() {
        guard dosi.status.takesMessages, dosiDictation.available, !listener.busy, !talkingToWindow else { return }
        workbench.sidebar.openDosi()
        let names = ["Dosi"] + sessions.shown.map(\.name) + projects.entries.map(\.name)
        dosiDictation.dictate(names: names) { [weak dosi] in dosi?.write($0) }
    }

    func open(_ target: DosiTarget) {
        switch link(to: target) {
        case let .session(session): activateSession(session.id)
        case let .project(project): openProject(project)
        case .sessions: workbench.section = .sessions
        case let .page(url): openExternalURL(url)
        case .projects, nil: break
        }
    }

    /// The conversation with Dosi is on the screen.
    var showsDosi: Bool {
        workbench.sidebar.showsDosi && windowShown()
    }

    var dosiCanvas: RuntimeSession? {
        dosi.canvas(on: workbench.dosiCanvasComputer ?? dosi.snapshot?.last?.device) ?? dosi.canvases.first
    }

    var showsDosiCanvas: Bool {
        workbench.sidebar.showsDosi && workbench.dosiCanvasShown && dosiCanvas != nil
    }

    var dosiCanvasNews: Bool {
        dosi.canvases.contains(where: canvas.hasNews)
    }

    var viewedDosiCanvas: String? {
        guard showsDosi, let shown = dosiCanvas, shown.kind == .remote, shown.canOpen else { return nil }
        return shown.id
    }

    func toggleDosiCanvas() {
        if showsDosiCanvas {
            workbench.dosiCanvasShown = false
        } else {
            workbench.showDosiCanvas()
        }
    }

    func followDosiCanvas() {
        guard showsDosi, let shown = dosiCanvas else { return }
        let opens = settings.opensCanvas && workbench.keyboard.writing == .dosi
        if canvas.follow(shown, open: workbench.dosiCanvasShown, opens: opens).revealed {
            workbench.showDosiCanvas()
        }
    }

    func viewDosiCanvas() {
        let wanted = viewedDosiCanvas
        guard wanted != dosiCanvasViewed else { return }
        if let old = dosiCanvasViewed {
            sessions.disconnect(old)
        }
        dosiCanvasViewed = wanted
        reportScreen()
        guard let wanted else { return }
        Task {
            try? await sessions.open(wanted)
        }
    }

    func askDosi(about words: String) {
        dosi.ask(about: words)
        workbench.askDosi()
    }
}
