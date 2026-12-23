import AppKit
import KodosiApp
import KodosiBridge
import KodosiDesign
import KodosiTerminal
import KodosiTerminalSessions

/// A key that waits. A paste also knows which copy it is about.
struct HeldKey {
    let event: NSEvent
    var clipboard: Int?
}

extension AppDependencies {
    /// What the person types from now on is for this session. It waits until a view of the session has the keyboard, because the
    /// last one keeps it for a moment.
    func holdKeys(for id: String, _ pick: WorkbenchState.Pick) {
        let ready = switch pick {
        case .tile: takesKeys(id)
        case .same: keyView(of: id) != nil
        case .moved: false
        }
        if !ready {
            keysFrom = AppWindow.main.window?.firstResponder
            typeAhead.hold(for: id)
        } else if typeAhead.session != id {
            typeAhead.drop()
        }
    }

    private func takesKeys(_ id: String) -> Bool {
        guard let session = session(id) else { return false }
        return workbench.showsChat(session) ? chats.chat(id).canWrite : sessions.live[id]?.state == .rendered
    }

    /// The view that has the keyboard, if what a person types there goes to this session.
    private func keyView(of id: String) -> NSView? {
        guard let session = session(id), let window = AppWindow.main.window, window.isKeyWindow,
              let view = window.firstResponder as? NSView, !view.isHiddenOrHasHiddenAncestor else { return nil }
        let takes = if workbench.showsChat(session) {
            (view as? ComposerTextView)?.types(in: chats.chat(id))
        } else {
            sessions.live[id]?.renderer.acceptsInput(from: view)
        }
        return takes == true ? view : nil
    }

    /// True when the key waits for the session that the person picked.
    func waits(_ event: NSEvent) -> Bool {
        guard let id = typeAhead.session else { return false }
        let pastes = event.charactersIgnoringModifiers?.lowercased() == "v"
            && event.modifierFlags.intersection([.command, .control, .option, .shift]) == .command
        // A field that took the keyboard since the pick, like the one for a name, keeps what is typed there.
        let elsewhere = event.window?.firstResponder is NSText && event.window?.firstResponder !== keysFrom && keyView(of: id) == nil
        guard AppWindow(event.window) == .main, sheet == nil, !elsewhere, pastes || !event.modifierFlags.contains(.command) else {
            typeAhead.interrupt()
            return false
        }
        let key = HeldKey(event: event, clipboard: pastes ? NSPasteboard.general.changeCount : nil)
        return typeAhead.takes(key, at: event.timestamp, endsLine: ["\r", "\u{3}", "\u{1b}"].contains(event.characters))
    }

    /// A view of this session says that it has the keyboard.
    func giveHeldKeys(to id: String) {
        guard typeAhead.session == id else { return }
        // AppKit first finishes changing the first responder.
        DispatchQueue.main.async { [self] in
            guard let session = session(id), let view = keyView(of: id) else { return }
            // Words that were typed blindly never answer a question.
            let takes = !workbench.showsChat(session) || chats.chat(id).canWriteMessage
            for key in typeAhead.arrive(at: id, takes: takes) {
                guard keyView(of: id) === view else { return }
                guard let clipboard = key.clipboard else {
                    view.keyDown(with: key.event)
                    continue
                }
                guard NSPasteboard.general.changeCount == clipboard, view.tryToPerform(#selector(NSText.paste(_:)), with: nil) else { return }
            }
        }
    }
}
