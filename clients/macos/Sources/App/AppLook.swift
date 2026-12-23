import AppKit
import KodosiBridge
import KodosiDesign
import Observation
import SwiftUI

/// How Kodosi looks on this Mac: as the person chose, or as the Mac does.
@Observable
final class AppLook {
    private var systemDark = false
    private var chosen = ThemePreference.defaultValue
    private let settings: DesktopSettings
    @ObservationIgnored private let defaults: UserDefaults
    @ObservationIgnored private var system: NSKeyValueObservation?
    @ObservationIgnored private var choices: Task<Void, Never>?

    init(settings: DesktopSettings, defaults: UserDefaults) {
        self.settings = settings
        self.defaults = defaults
    }

    var theme: AppTheme {
        chosen.resolve(systemColorScheme: systemDark ? .dark : .light)
    }

    var terminals: TerminalLook {
        settings.keepsTerminalsDark || theme.isDark ? .dark : .light
    }

    func watch() {
        readChoice()
        system = NSApp.observe(\.effectiveAppearance, options: [.initial, .new]) { [weak self] _, change in
            let dark = change.newValue?.bestMatch(from: [.aqua, .darkAqua]) == .darkAqua
            MainActor.assumeIsolated {
                if self?.systemDark != dark { self?.systemDark = dark }
            }
        }
        choices = Task { [weak self, defaults] in
            for await _ in NotificationCenter.default.notifications(named: UserDefaults.didChangeNotification, object: defaults) {
                self?.readChoice()
            }
        }
    }

    private func readChoice() {
        let choice = defaults.string(forKey: ThemePreference.storageKey).flatMap(ThemePreference.init(rawValue:)) ?? .defaultValue
        if choice != chosen { chosen = choice }
    }
}
