import AppKit
import Foundation
import KodosiBridge

extension AppDependencies {
    var quickFolder: String? {
        [selectedLocalDirectory, settings.lastWorkingDir, storageBootstrap.defaultWorkingDirectory?.path]
            .compactMap(\.self)
            .first { folder in
                var isFolder: ObjCBool = false
                return FileManager.default.fileExists(atPath: folder, isDirectory: &isFolder) && isFolder.boolValue
            }
    }

    var selectedAgentTerminal: String? {
        workbench.selectedSessionId.flatMap(session).flatMap { $0.kind == .local && $0.program != nil ? $0.id : nil }
    }

    func openQuickTerminal(like: String? = nil) {
        if let event = NSApp?.currentEvent, event.type == .keyDown, event.isARepeat {
            return
        }
        guard !startsQuickTerminal else { return }
        workbench.overlay = nil
        let started = UUID().uuidString
        guard workbench.hasRoom(for: started) else {
            show(stageFullMessage)
            return
        }
        holdKeys(for: started, .moved)
        startsQuickTerminal = true
        let directory = quickFolder
        Task { [weak self] in
            guard let self else { return }
            defer { startsQuickTerminal = false }
            do {
                let id = try await start(SessionStart(directory: directory, like: like))
                typeAhead.follow(started, to: id)
                if let id { activateSession(id) }
            } catch {
                typeAhead.follow(started, to: nil)
                commands.report(error)
            }
        }
    }
}
