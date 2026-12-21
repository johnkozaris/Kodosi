import AppKit

final class TerminalTypeAhead {
    private static let patience = Duration.seconds(2)
    private static let limit = 256

    private var monitor: Any?
    private var keys: [NSEvent] = []
    private weak var window: NSWindow?
    private var clipboard: Int?
    private var request: UUID?
    private var terminal: String?
    private var expiry: Task<Void, Never>?

    var isHolding: Bool {
        monitor != nil
    }

    func hold() -> UUID {
        drop()
        let request = UUID()
        self.request = request
        window = NSApp.keyWindow
        expiry = Task { [weak self] in
            try? await Task.sleep(for: Self.patience)
            guard !Task.isCancelled else { return }
            self?.drop()
        }
        monitor = NSEvent.addLocalMonitorForEvents(matching: [.keyDown, .leftMouseDown, .rightMouseDown]) { [weak self] event in
            guard let self else { return event }
            guard event.type == .keyDown, let window, event.window === window else {
                drop()
                return event
            }
            if event.modifierFlags.contains(.command) {
                guard event.charactersIgnoringModifiers?.lowercased() == "v",
                      event.modifierFlags.isDisjoint(with: [.control, .option, .shift])
                else {
                    drop()
                    return event
                }
                if clipboard == nil { clipboard = NSPasteboard.general.changeCount }
            }
            if keys.count < Self.limit { keys.append(event) }
            return nil
        }
        return request
    }

    func expect(_ id: String?, for request: UUID) {
        guard self.request == request else { return }
        guard let id else { return drop() }
        terminal = id
    }

    func deliver(to id: String, accepts: @escaping (NSView) -> Bool) {
        guard id == terminal, let request else { return }
        // Keep capturing until AppKit has finished changing the first responder.
        DispatchQueue.main.async { [weak self] in
            guard let self, self.request == request else { return }
            let held = keys
            let paste = clipboard
            let window = window
            drop()
            guard let window, let target = window.firstResponder as? NSView else { return }
            for event in held {
                guard window.isKeyWindow, window.firstResponder === target, !target.isHiddenOrHasHiddenAncestor,
                      accepts(target) else { return }
                if event.modifierFlags.contains(.command) {
                    guard NSPasteboard.general.changeCount == paste, target.tryToPerform(#selector(NSText.paste(_:)), with: nil) else { return }
                } else {
                    target.keyDown(with: event)
                }
            }
        }
    }

    func drop() {
        expiry?.cancel()
        expiry = nil
        if let monitor {
            NSEvent.removeMonitor(monitor)
        }
        monitor = nil
        keys = []
        window = nil
        clipboard = nil
        request = nil
        terminal = nil
    }
}
