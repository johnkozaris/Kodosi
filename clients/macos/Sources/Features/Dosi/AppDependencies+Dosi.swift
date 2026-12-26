import KodosiBridge
import KodosiDesign
import KodosiLinks

extension AppDependencies {
    /// What the conversation with Dosi opens and asks in this app.
    func makeDosiPlace() -> DosiPlace {
        DosiPlace(
            dosi: dosi,
            terminal: { [weak self] in self?.terminal(named: $0) },
            project: { [weak self] in self?.project(named: $0) },
            sessions: { [weak self] in self?.sessions.shown ?? [] },
            projects: { [weak self] in self?.projects.entries ?? [] },
            open: { [weak self] in self?.open($0) },
            show: { [weak self] session, item in
                self?.canvas.open(item, in: session)
                self?.workbench.showDosiCanvas(on: session.hostDeviceId)
            },
            links: { [weak self] canvas in
                self?.links(of: canvas) { [weak self] in self?.workbench.showDosiCanvas(on: canvas.hostDeviceId) }
            },
            send: { [weak self] in self?.sendToDosi($0) },
            canSend: { [weak self] in self?.dosi.status.takesMessages == true },
            openSettings: { [weak self] in self?.workbench.showDosiSettings() },
        )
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
            if !workbench.sidebar.showsDosi { keys.holdForField() }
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
        case let .session(session): opener.open(session.id)
        case let .project(project): openProject(project)
        case .sessions: workbench.section = .sessions
        case let .page(url): ExternalOpen.open(url)
        case .projects, nil: break
        }
    }

    /// The conversation with Dosi is on the screen.
    var showsDosi: Bool {
        workbench.sidebar.showsDosi && windows.mainShown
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

    func toggleDosiCanvas() {
        if showsDosiCanvas {
            workbench.dosiCanvasShown = false
        } else {
            workbench.showDosiCanvas()
        }
    }

    var dosiCanvasSight: CanvasSight? {
        guard showsDosi, let shown = dosiCanvas else { return nil }
        return CanvasSight(session: shown.id, canvas: shown.canvas, open: workbench.dosiCanvasShown,
                           opens: settings.opensCanvas && workbench.keyboard.writing == .dosi)
    }

    func follow(dosi sight: CanvasSight?) {
        if let sight, news(in: sight).revealed {
            workbench.showDosiCanvas()
        }
    }

    func askDosi(about words: String) {
        dosi.ask(about: words)
        workbench.askDosi()
    }
}
