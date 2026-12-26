import AppKit
import KodosiApp
import KodosiBridge
import KodosiLinks

extension AppDependencies {
    /// The canvas beside the sessions of the stage.
    var stageCanvasPlace: CanvasPlace {
        CanvasPlace(open: stage.canvas) { [self] session, section in
            stage.openCanvas(session.id, at: section)
        } hide: { [self] in
            stage.canvas.map(canvas.closeCanvas)
            stage.hideCanvas()
        }
    }

    /// The canvas beside the session that a project's page shows.
    func canvasPlace(in workspace: ProjectWorkspace, showing current: RuntimeSession) -> CanvasPlace {
        CanvasPlace(open: workspace.showsCanvas ? current.id : nil) { [self] session, section in
            if let section {
                canvas.show(section, in: session)
            } else {
                canvas.open(session)
            }
            workspace.selectedTerminal = session.id
            workspace.showsCanvas = true
        } hide: { [self] in
            canvas.closeCanvas(current.id)
            workspace.showsCanvas = false
            workspace.canvasArrangement.wide = false
        }
    }

    // MARK: Beside the session in front

    var frontCanvas: CanvasSight? {
        guard let id = frontSessionId, let session = session(id) else { return nil }
        return CanvasSight(session: id, canvas: session.canvas, open: canvasOpen(id), opens: settings.opensCanvas)
    }

    func follow(_ sight: CanvasSight?) {
        if let sight, news(in: sight).revealed {
            showCanvas(sight.session)
        }
    }

    func canvasOpen(_ id: String) -> Bool {
        guard session(id) != nil else { return false }
        switch workbench.section {
        case .sessions: return stage.canvas == id
        case .projects: return workbench.workspace?.showsCanvas == true
        case .people, .settings: return false
        }
    }

    func showCanvas(_ id: String) {
        switch workbench.section {
        case .sessions: stage.showCanvas(id)
        case .projects: workbench.workspace?.showsCanvas = true
        case .people, .settings: break
        }
    }

    func openCanvas(_ shown: CanvasShown, of session: RuntimeSession) {
        canvas.open(shown, in: session)
        showCanvas(session.id)
    }

    func stageLinks(of session: RuntimeSession) -> SessionLinks {
        links(of: session) { [self] in showCanvas(session.id) }
    }

    // MARK: Files

    func addFile(to session: RuntimeSession) -> Bool {
        let panel = NSOpenPanel()
        panel.allowsMultipleSelection = true
        panel.canChooseDirectories = false
        guard panel.runModal() == .OK else { return false }
        add(panel.urls, to: session)
        return true
    }

    func add(_ files: [URL], to session: RuntimeSession) {
        commands.attempt { [self] in
            for file in files {
                try await canvas.attach(file, in: session.id)
            }
        }
    }
}
