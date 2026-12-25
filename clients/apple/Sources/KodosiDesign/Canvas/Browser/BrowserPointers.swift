import KodosiBridge
import SwiftUI

struct AgentPointerLayer: View {
    @Environment(\.theme) private var theme
    let browser: CanvasBrowser
    let feed: BrowserFeed
    @State private var shown: BrowserDoing?
    @State private var clicks = 0

    var body: some View {
        GeometryReader { geometry in
            if let shown, let point = shown.point, let at = feed.viewPoint(x: Double(point.x), y: Double(point.y), in: geometry.size) {
                let kind = AgentKind(agentName: shown.agent)
                CanvasPointer(target: CGRect(origin: at, size: .zero), viewport: geometry.size,
                              clicks: shown.kind == .click ? clicks : 0, pressed: browser.doing?.kind == .click)
                {
                    AgentMark(kind: kind, size: 18, activity: browser.doing == nil ? .awake : .working)
                }
                .animation(theme.motion.snappy, value: point)
                .transition(.opacity)
            }
        }
        .allowsHitTesting(false)
        .accessibilityHidden(true)
        .onChange(of: browser.doing) { _, doing in
            guard let doing, doing.point != nil, browser.highlight == nil else { return }
            shown = doing
            if doing.kind == .click {
                clicks += 1
            }
        }
        .onChange(of: browser.highlight != nil) { _, highlighted in
            if highlighted {
                withAnimation(theme.motion.fade) { shown = nil }
            }
        }
        .onChange(of: feed.touches) {
            withAnimation(theme.motion.fade) { shown = nil }
        }
        .onChange(of: browser.activeTab?.url) {
            withAnimation(theme.motion.fade) { shown = nil }
        }
        .task(id: browser.doing == nil) {
            guard browser.doing == nil, shown != nil else { return }
            try? await Task.sleep(for: .seconds(1))
            guard !Task.isCancelled else { return }
            withAnimation(theme.motion.fade) { shown = nil }
        }
    }
}

struct BrowserPointersLayer: View {
    @Environment(\.theme) private var theme
    let feed: BrowserFeed

    var body: some View {
        GeometryReader { geometry in
            ForEach(feed.pointers) { pointer in
                if let at = feed.viewPoint(x: pointer.x, y: pointer.y, in: geometry.size) {
                    let tint = PersonTint.color(for: pointer.person)
                    CanvasPointer(target: CGRect(origin: at, size: .zero), viewport: geometry.size, color: tint) {
                        Text(verbatim: pointer.name).appTextStyle(.caption).lineLimit(1)
                            .foregroundStyle(.white)
                            .padding(.horizontal, 5).padding(.vertical, 1)
                            .background(Capsule().fill(tint))
                    }
                    .animation(theme.motion.reduced ? nil : .linear(duration: 1.0 / 30), value: pointer)
                }
            }
        }
        .allowsHitTesting(false)
        .accessibilityHidden(true)
    }
}

struct AgentHighlightLayer: View {
    @Environment(\.theme) private var theme
    let browser: CanvasBrowser
    let feed: BrowserFeed
    @State private var shown: BrowserHighlight?

    var body: some View {
        GeometryReader { geometry in
            if let shown,
               let topLeft = feed.viewPoint(x: Double(shown.x), y: Double(shown.y), in: geometry.size),
               let bottomRight = feed.viewPoint(x: Double(shown.x + shown.width), y: Double(shown.y + shown.height), in: geometry.size),
               bottomRight.x > 0, bottomRight.y > 0, topLeft.x < geometry.size.width, topLeft.y < geometry.size.height
            {
                let kind = AgentKind(agentName: shown.agent)
                let rect = CGRect(x: topLeft.x, y: topLeft.y, width: bottomRight.x - topLeft.x, height: bottomRight.y - topLeft.y)
                CanvasPointer(target: rect, viewport: geometry.size, pointing: true) {
                    AgentMark(kind: kind, size: 18, activity: .awake)
                }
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
