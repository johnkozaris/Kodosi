#if os(macOS)
    import AppKit
    import Foundation
    @testable import KodosiDesign
    import KodosiLinks
    import SwiftUI
    import Testing
    import WebKit

    @MainActor
    @Suite(.serialized)
    struct CanvasPageTests {
        init() {
            _ = NSApplication.shared
        }

        @Test(.timeLimit(.minutes(1))) func `a canvas page opens the links that a person clicks in it, not those that its scripts click`() async throws {
            let frame = CanvasFrame()
            let opened = AsyncStream<String>.makeStream()
            frame.links.decide = { url, _ in
                ClickedLink(shown: url, decision: URL(string: url).map(ClickedLink.Decision.open) ?? .refuse(.malformed))
            }
            frame.links.open = OpenURLAction { url in
                opened.continuation.yield(url.absoluteString)
                return .handled
            }
            let window = NSWindow(contentRect: NSRect(x: 0, y: 0, width: 320, height: 240), styleMask: [.titled], backing: .buffered, defer: false)
            window.isReleasedWhenClosed = false
            window.contentView = NSHostingView(rootView: WebView(frame.page))
            defer { window.close() }
            try await show(#"<p style="position: fixed; inset: 0">An earlier page</p>"#, in: frame, window: window)
            let page = try #require(webView(in: window.contentView))
            click(page)
            try await show("""
            <a id="script" href="https://example.com/script">script</a>
            <a href="https://example.com/person" style="position: fixed; inset: 0">person</a>
            <script>document.getElementById("script").click()</script>
            """, in: frame, window: window)
            _ = try await frame.page.callJavaScript("document.getElementById('script').click()")
            click(page)
            var events = opened.stream.makeAsyncIterator()
            let first = await events.next()
            #expect(first == "https://example.com/person")

            // The bundled editors create a detached anchor in response to a real user action.
            try await show("""
            <button style="position: fixed; inset: 0" onclick="
              const link = document.createElement('a');
              link.href = 'https://example.com/document';
              link.target = '_blank';
              link.click();
            ">Follow</button>
            """, in: frame, window: window)
            click(page)
            #expect(await events.next() == "https://example.com/document")
        }
    }

    @MainActor
    private func show(_ html: String, in frame: CanvasFrame, window: NSWindow) async throws {
        await frame.show(Data(html.utf8), revision: (frame.revision ?? 0) + 1)
        window.contentView?.layoutSubtreeIfNeeded()
        try await frame.page.waitForCanvasDrawing()
    }

    @MainActor
    private func webView(in view: NSView?) -> WKWebView? {
        guard let view else { return nil }
        return view as? WKWebView ?? view.subviews.lazy.compactMap { webView(in: $0) }.first
    }

    @MainActor
    private func click(_ view: NSView) {
        let location = view.convert(NSPoint(x: view.bounds.midX, y: view.bounds.midY), to: nil)
        for (type, pressure) in [(NSEvent.EventType.leftMouseDown, Float(1)), (.leftMouseUp, 0)] {
            guard let event = NSEvent.mouseEvent(with: type, location: location, modifierFlags: [], timestamp: ProcessInfo.processInfo.systemUptime,
                                                 windowNumber: view.window?.windowNumber ?? 0, context: nil, eventNumber: 0, clickCount: 1,
                                                 pressure: pressure)
            else { continue }
            if type == .leftMouseDown {
                view.mouseDown(with: event)
            } else {
                view.mouseUp(with: event)
            }
        }
    }
#endif
