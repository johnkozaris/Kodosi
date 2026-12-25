import KodosiBridge

/// Which sessions the window shows now.
extension AppDependencies {
    var shownSessionIds: [String] {
        guard windows.mainShown else { return [] }
        return (stage.staged.filter { session($0) != nil && isShown($0) } + [viewedDosiCanvas].compactMap(\.self)).sorted()
    }

    /// The sessions of the last start may still come. Who types already means one of them, so nothing else takes the keyboard.
    var stageAwaits: Bool {
        account.online && (account.state.step == .restoring || stage.awaits && !sessions.listed)
    }

    /// Shows the terminal or the chat of a session. What the person types from now on waits for that view.
    func pick(_ face: SessionFace, of session: RuntimeSession) {
        if face != session.shownFace { keys.hold(for: session.id, .moved) }
        sessions.pick(face, of: session.id)
    }

    /// The session that the person works in.
    var frontSessionId: String? {
        guard windows.mainShown else { return nil }
        let staged = stage.staged
        switch workbench.section {
        case .sessions:
            if let focused = stage.focused {
                return staged.contains(focused) ? focused : nil
            }
            if let selected = stage.selected, staged.contains(selected) {
                return selected
            }
            return staged.count == 1 ? staged.first : nil
        case .projects:
            return staged.first(where: isShown)
        case .people, .settings:
            return nil
        }
    }

    private func isShown(_ id: String) -> Bool {
        guard stage.staged.contains(id) else { return false }
        switch workbench.section {
        case .sessions:
            return stage.focused == nil || stage.focused == id
        case .projects:
            guard let project = workbench.selectedProjectId, session(id)?.projectId == project, let workspace = workbench.workspace else {
                return false
            }
            return workspace.part == .sessions && workspace.selectedTerminal == id
        case .people, .settings:
            return false
        }
    }
}
