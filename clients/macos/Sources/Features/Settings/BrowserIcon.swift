import AppKit
import KodosiDesign
import SwiftUI

/// The icon of a browser on this Mac.
struct BrowserIcon: View {
    private static let apps = [
        "chrome": "com.google.Chrome", "edge": "com.microsoft.edgemac", "brave": "com.brave.Browser",
        "chromium": "org.chromium.Chromium", "arc": "company.thebrowser.Browser", "vivaldi": "com.vivaldi.Vivaldi",
        "firefox": "org.mozilla.firefox", "safari": "com.apple.Safari",
    ]
    private static var icons: [String: NSImage] = [:]

    let browser: String

    var body: some View {
        if let icon = Self.icon(of: browser) {
            Image(nsImage: icon).resizable().interpolation(.high).frame(width: 28, height: 28)
                .accessibilityHidden(true)
        } else {
            IconTile(symbol: .web, tint: TileTint.teal, size: 28)
        }
    }

    private static func icon(of browser: String) -> NSImage? {
        if let icon = icons[browser] {
            return icon
        }
        guard let identifier = apps[browser],
              let app = NSWorkspace.shared.urlForApplication(withBundleIdentifier: identifier) else { return nil }
        let icon = NSWorkspace.shared.icon(forFile: app.path(percentEncoded: false))
        icons[browser] = icon
        return icon
    }
}
