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

    var dosiLine: String {
        switch dosi.state {
        case .unavailable: return String(localized: "Set up Dosi")
        case .stopping: return String(localized: "Dosi is stopping")
        case .working:
            if let remote = dosi.snapshot?.remote {
                return String(localized: "Dosi is working on \(remote.computer)")
            }
            return String(localized: "Dosi is working")
        case .connecting: return String(localized: "Connecting")
        case .idle, .off:
            if !dosi.openQuestions.isEmpty {
                return String(localized: "Dosi has a question")
            }
            return dosi.unseen ? String(localized: "Dosi answered") : String(localized: "Ask Dosi")
        }
    }

    func openDosi() {
        if dosi.state == .unavailable {
            workbench.showDosiSettings()
        } else {
            workbench.askDosi()
        }
    }

    func toggleDosi() {
        if dosi.state == .unavailable {
            workbench.showDosiSettings()
        } else {
            workbench.toggleDosi()
        }
    }

    var canAskDosi: Bool {
        workbench.dosiOn && dosi.canSend
    }

    /// Dosi listens to a call, not one of the sessions.
    var callForDosi: Bool {
        listener.busy && listener.target == nil
    }

    func dictateToDosi() {
        guard canAskDosi, dosiDictation.available, !listener.busy, !talkingToWindow else { return }
        workbench.openDosi()
        let names = ["Dosi"] + listedSessions.map(\.name) + projects.entries.map(\.name)
        dosiDictation.dictate(names: names) { [weak dosi] words in
            guard let dosi else { return }
            dosi.draft = TalkWords.joined(dosi.draft, words)
        }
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

    var dosiCanvas: RuntimeSession? {
        dosi.canvas(on: workbench.dosiCanvasComputer ?? dosi.snapshot?.last?.device) ?? dosi.canvases.first
    }

    var showsDosiCanvas: Bool {
        workbench.dosiOpen && workbench.dosiCanvasShown && !workbench.sidebarCollapsed && dosiCanvas != nil
    }

    var dosiCanvasNews: Bool {
        dosi.canvases.contains(where: canvas.hasNews)
    }

    var viewedDosiCanvas: String? {
        guard workbench.dosiOpen, !workbench.sidebarCollapsed, let shown = dosiCanvas, shown.kind == .remote, shown.canOpen,
              windowShown() else { return nil }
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
        guard windowShown(), workbench.dosiOpen, !workbench.sidebarCollapsed, let shown = dosiCanvas else { return }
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
        reportVisible()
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
