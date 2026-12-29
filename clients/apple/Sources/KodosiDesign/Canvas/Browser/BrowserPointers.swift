import KodosiBridge
import SwiftUI

struct BrowserPointersLayer: View {
    @Environment(\.theme) private var theme
    let feed: BrowserFeed

    var body: some View {
        GeometryReader { geometry in
            ForEach(feed.pointers) { pointer in
                if let at = feed.viewPoint(x: pointer.x, y: pointer.y, in: geometry.size) {
                    CanvasPointer(target: CGRect(origin: at, size: .zero), viewport: geometry.size, person: pointer)
                        .animation(theme.motion.reduced ? nil : .linear(duration: 1.0 / 30), value: pointer)
                }
            }
        }
        .allowsHitTesting(false)
        .accessibilityHidden(true)
    }
}

struct AgentPointerLayer: View {
    @Environment(\.theme) private var theme
    let browser: CanvasBrowser
    let feed: BrowserFeed
    let session: RuntimeSession
    @State private var shown: BrowserHighlight?

    var body: some View {
        GeometryReader { geometry in
            if let shown,
               let topLeft = feed.viewPoint(x: Double(shown.x), y: Double(shown.y), in: geometry.size),
               let bottomRight = feed.viewPoint(x: Double(shown.x + shown.width), y: Double(shown.y + shown.height), in: geometry.size),
               bottomRight.x > 0, bottomRight.y > 0, topLeft.x < geometry.size.width, topLeft.y < geometry.size.height
            {
                let rect = CGRect(x: topLeft.x, y: topLeft.y, width: bottomRight.x - topLeft.x, height: bottomRight.y - topLeft.y)
                let click = browser.doing == .click
                CanvasPointer(target: rect, viewport: geometry.size, session: session,
                              clicks: click ? Int(truncatingIfNeeded: shown.at) : 0, pressed: click)
                    .animation(theme.motion.snappy, value: shown)
                    .transition(.opacity)
            }
        }
        .allowsHitTesting(false)
        .accessibilityHidden(true)
        .onChange(of: browser.highlight, initial: true) { _, highlight in
            let next = highlight.flatMap { $0.at == feed.dismissedHighlight ? nil : $0 }
            withAnimation(theme.motion.fade) { shown = next }
        }
        .onChange(of: feed.touches) {
            if let at = shown?.at {
                feed.dismissedHighlight = at
            }
            withAnimation(theme.motion.fade) { shown = nil }
        }
    }
}
