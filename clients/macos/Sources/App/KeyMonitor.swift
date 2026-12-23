import AppKit

/// Sees each key and click before the window that it is for.
final class KeyMonitor {
    /// Takes the keys in place of the app, while the person sets a shortcut.
    var recorder: ((NSEvent) -> Bool)?
    private var monitor: Any?

    /// `takes` answers whether an event goes no further.
    func start(_ takes: @escaping (NSEvent) -> Bool) {
        guard monitor == nil else { return }
        monitor = NSEvent.addLocalMonitorForEvents(matching: [.keyDown, .leftMouseDown, .rightMouseDown]) { takes($0) ? nil : $0 }
    }

    isolated deinit {
        if let monitor { NSEvent.removeMonitor(monitor) }
    }
}
