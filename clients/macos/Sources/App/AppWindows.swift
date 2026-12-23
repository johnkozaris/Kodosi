import AppKit
import KodosiApp
import Observation

/// The windows of the app, and what of them the person has before them.
@Observable
final class AppWindows {
    /// Kodosi is the app in front.
    var active = false
    /// Some of the main window is on the screen.
    var mainShown = false
    var notesFront = false
    /// The window that a question about sharing covers.
    var question: AppWindow?

    @ObservationIgnored var openMain: () -> Void = {}
    @ObservationIgnored var openNotes: () -> Void = {}
    @ObservationIgnored var closeNotes: () -> Void = {}
    @ObservationIgnored var bringToFront: () -> Void = { AppWindow.main.bringToFront() }
    @ObservationIgnored var askAttention: () -> Void = { _ = NSApp.requestUserAttention(.informationalRequest) }
    @ObservationIgnored private var watching: [Task<Void, Never>] = []

    /// The main window has the person's eyes.
    var inFront: Bool {
        active && !notesFront
    }

    func showMain() {
        openMain()
        bringToFront()
    }

    func watch() {
        look()
        let looks = [NSApplication.didBecomeActiveNotification, NSApplication.didResignActiveNotification,
                     NSWindow.didChangeOcclusionStateNotification, NSWindow.didBecomeKeyNotification, NSWindow.didResignKeyNotification]
        watching = looks.map { name in
            Task { [weak self] in
                for await _ in NotificationCenter.default.notifications(named: name) {
                    self?.look()
                }
            }
        }
    }

    private func look() {
        keep(\.active, NSApp.isActive)
        keep(\.mainShown, AppWindow.main.window?.occlusionState.contains(.visible) == true)
        keep(\.notesFront, AppWindow(NSApp.keyWindow) == .notes)
    }

    private func keep(_ value: ReferenceWritableKeyPath<AppWindows, Bool>, _ next: Bool) {
        if self[keyPath: value] != next { self[keyPath: value] = next }
    }
}
