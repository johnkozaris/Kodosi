import UIKit

/// The phone does not go dark while it talks with Dosi, and while a session is open if the person wants that.
enum ScreenAwake {
    static let storageKey = "terminal.keepScreenOn"
    private static var sessions = 0
    private static var talks = false

    static func talk(on: Bool) {
        talks = on
        update()
    }

    static func sessionShown() {
        sessions += 1
        update()
    }

    static func sessionGone() {
        sessions = max(0, sessions - 1)
        update()
    }

    static func update() {
        UIApplication.shared.isIdleTimerDisabled = talks || (sessions > 0 && UserDefaults.standard.bool(forKey: storageKey))
    }
}
