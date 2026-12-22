import AppKit
import KodosiBridge

extension AppDependencies {
    /// The canvas beside the sessions of the stage.
    var stageCanvasPlace: CanvasPlace {
        CanvasPlace(open: workbench.canvasSessionId) { [self] session, section in
            workbench.openCanvas(session.id, at: section)
        } hide: { [self] in
            workbench.canvasSessionId.map(canvas.closeCanvas)
            workbench.hideCanvas()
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
            workspace.canvasWide = false
        }
    }

    func openBrowser(of session: RuntimeSession) {
        Task {
            do {
                try await canvas.openBrowser(of: session)
            } catch { show(error) }
        }
    }

    func openScreen(of session: RuntimeSession) {
        Task {
            do {
                try await canvas.openScreen(of: session)
            } catch { show(error) }
        }
    }

    func addFile(to session: RuntimeSession) -> Bool {
        let panel = NSOpenPanel()
        panel.allowsMultipleSelection = true
        panel.canChooseDirectories = false
        guard panel.runModal() == .OK else { return false }
        add(panel.urls, to: session)
        return true
    }

    func add(_ files: [URL], to session: RuntimeSession) {
        Task {
            do {
                for file in files {
                    try await canvas.attach(file, in: session.id)
                }
            } catch { show(error) }
        }
    }
}
