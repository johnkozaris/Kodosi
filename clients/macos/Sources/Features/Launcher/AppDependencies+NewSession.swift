import AppKit
import Foundation
import KodosiBridge
import KodosiTerminal
import KodosiTerminalSessions

extension AppDependencies {
    var launcher: LauncherState { launcher(for: nil) }

    func openLauncher(projectId: String? = nil) {
        newSession.project = projectId
        let onStage = workbench.section == .sessions && !showsDosiCanvas
        let onHome = onStage && !stageAwaits && !stage.staged.contains { session($0) != nil }
        if onHome, projectId == nil {
            workbench.launcherFocus += 1
        } else {
            openField(in: .launcher)
        }
    }

    /// Starts a session and shows it.
    func open(_ session: SessionStart) async throws {
        if let id = try await start(session) {
            opener.open(id, inProject: session.projectId)
        }
    }

    func openSession(_ session: SessionStart) {
        commands.attempt { [weak self] in try await self?.open(session) }
    }

    var selectedLocalDirectory: String? {
        stage.selected.flatMap(session)?.localDirectory
    }

    // MARK: At once, with a shortcut

    var selectedAgentTerminal: String? {
        stage.selected.flatMap(session).flatMap { $0.kind == .local && $0.program != nil ? $0.id : nil }
    }

    func openQuickTerminal(like: String? = nil) {
        if let event = NSApp?.currentEvent, event.type == .keyDown, event.isARepeat {
            return
        }
        guard !startsQuickTerminal else { return }
        workbench.overlay = nil
        let started = UUID().uuidString
        guard opener.hasRoom(for: started) else { return }
        keys.hold(for: started, .moved)
        startsQuickTerminal = true
        let directory = quickFolder
        Task { [weak self] in
            guard let self else { return }
            defer { startsQuickTerminal = false }
            do {
                let id = try await start(SessionStart(directory: directory, like: like))
                keys.typeAhead.follow(started, to: id)
                if let id { opener.open(id) }
            } catch {
                keys.typeAhead.follow(started, to: nil)
                commands.report(error)
            }
        }
    }

    private var quickFolder: String? {
        [selectedLocalDirectory, settings.lastWorkingDir, storageBootstrap.defaultWorkingDirectory?.path]
            .compactMap(\.self)
            .first { folder in
                var isFolder: ObjCBool = false
                return FileManager.default.fileExists(atPath: folder, isDirectory: &isFolder) && isFolder.boolValue
            }
    }

    // MARK: The size of its terminal

    /// The room that a new session gets on the stage, so that its programs start with it.
    func startSize(computer: String?, projectId: String?) -> JSONValue? {
        guard computer == nil, projectId == nil, let room = stage.room,
              let scale = AppWindow.main.window?.backingScaleFactor,
              let cell = terminalCell(scale: scale),
              let grid = Self.startGrid(
                  room: room, tiles: stage.layout == .grid && stage.focused == nil ? stage.staged.count + 1 : 1,
                  scale: scale, cell: cell, style: TerminalStyle(settings: settings.terminalSettings, look: look.terminals),
              )
        else { return nil }
        return .object([
            "cols": .int(Int64(grid.columns)), "rows": .int(Int64(grid.rows)),
            "cellWidthPixels": .int(Int64(grid.cellWidthPixels)), "cellHeightPixels": .int(Int64(grid.cellHeightPixels)),
        ])
    }

    static func startGrid(
        room: CGSize, tiles: Int, scale: CGFloat, cell: DesktopSettings.TerminalCell, style: TerminalStyle,
    ) -> TerminalViewport? {
        SessionTilesLayout.frames(count: tiles, in: CGRect(origin: .zero, size: room)).last.map { tile in
            style.grid(
                fitting: SessionTileView.terminalSize(in: tile.size), scale: scale,
                cellWidthPixels: cell.width, cellHeightPixels: cell.height,
            )
        }
    }

    private func terminalCell(scale: CGFloat) -> DesktopSettings.TerminalCell? {
        if let live = sessions.live.viewportOnScreen {
            let cell = DesktopSettings.TerminalCell(width: live.cellWidthPixels, height: live.cellHeightPixels, scale: scale)
            if settings.terminalCell != cell {
                settings.terminalCell = cell
            }
        }
        return settings.terminalCell.flatMap { $0.scale == scale ? $0 : nil }
    }
}
