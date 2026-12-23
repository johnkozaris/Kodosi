import AppKit
import KodosiApp
import KodosiBridge
import KodosiTerminalSessions

/// A key that waits. A paste also knows which copy it is about.
struct HeldKey {
    let event: NSEvent
    var clipboard: Int?
}

extension AppDependencies {
    /// What the person types from now on is for this session. One that takes keys at once gets them from its view.
    func holdKeys(for id: String) {
        if !takesKeys(id) {
            typeAhead.hold(for: id)
        } else if typeAhead.session != id {
            typeAhead.drop()
        }
    }

    private func takesKeys(_ id: String) -> Bool {
        guard let session = session(id) else { return false }
        return workbench.showsChat(session) ? chats.chat(id).canWrite : sessions.live[id]?.state == .rendered
    }

    /// True when the key waits for the session that the person picked.
    func waits(_ event: NSEvent) -> Bool {
        guard typeAhead.session != nil else { return false }
        let pastes = event.charactersIgnoringModifiers?.lowercased() == "v"
            && event.modifierFlags.intersection([.command, .control, .option, .shift]) == .command
        guard AppWindow(event.window) == .main, sheet == nil, pastes || !event.modifierFlags.contains(.command) else {
            typeAhead.interrupt()
            return false
        }
        let key = HeldKey(event: event, clipboard: pastes ? NSPasteboard.general.changeCount : nil)
        return typeAhead.takes(key, at: event.timestamp, endsLine: ["\r", "\u{3}", "\u{1b}"].contains(event.characters))
    }

    /// This session has the keyboard now, and `accepts` says whether the view that has it is the right one.
    func giveHeldKeys(to id: String, accepts: @escaping (NSView) -> Bool) {
        guard typeAhead.session == id else { return }
        // Keys wait until AppKit has finished changing the first responder.
        DispatchQueue.main.async { [self] in
            let keys = typeAhead.arrive(at: id)
            guard let window = AppWindow.main.window, let target = window.firstResponder as? NSView else { return }
            for key in keys {
                guard window.isKeyWindow, window.firstResponder === target, !target.isHiddenOrHasHiddenAncestor, accepts(target) else { return }
                guard let clipboard = key.clipboard else {
                    target.keyDown(with: key.event)
                    continue
                }
                guard NSPasteboard.general.changeCount == clipboard, target.tryToPerform(#selector(NSText.paste(_:)), with: nil) else { return }
            }
        }
    }
}
