#if os(macOS)
    import AppKit
    import SwiftUI
    import WebKit

    /// Gives the keyboard to the page that lies before it, once that page is `ready`. One that nobody `asked` for takes it
    /// only from what it covers.
    struct PageKeyboard: NSViewRepresentable {
        let scheme: String
        let ready: Bool
        let asked: Bool

        func makeNSView(context _: Context) -> Probe {
            Probe(scheme: scheme)
        }

        func updateNSView(_ probe: Probe, context _: Context) {
            probe.give(ready, asked: asked)
        }

        final class Probe: NSView {
            private let scheme: String
            private var (ready, asked) = (false, false)

            init(scheme: String) {
                self.scheme = scheme
                super.init(frame: .zero)
            }

            @available(*, unavailable)
            required init?(coder _: NSCoder) {
                fatalError("init(coder:) is not available")
            }

            func give(_ ready: Bool, asked: Bool) {
                guard (ready, asked) != (self.ready, self.asked) else { return }
                (self.ready, self.asked) = (ready, asked)
                settleSoon()
            }

            override func hitTest(_: NSPoint) -> NSView? {
                nil
            }

            override func viewDidMoveToWindow() {
                super.viewDidMoveToWindow()
                settleSoon()
            }

            private func settleSoon() {
                Task { [weak self] in
                    await Task.yield()
                    self?.settle()
                }
            }

            private func settle() {
                guard ready, let window, let page = window.contentView?.page(of: scheme, at: place) else { return }
                let holder = window.firstResponder as? NSView
                guard holder?.isDescendant(of: page) != true, asked || holder?.place.intersects(place) == true else { return }
                window.makeFirstResponder(page)
            }
        }
    }

    public extension CanvasMarksPages {
        /// Marks that just closed had the keyboard of this window. Their page can still be there, and else nobody has it.
        static func hadKeys(of window: NSWindow?) -> Bool {
            guard let holder = window?.firstResponder else { return false }
            return holder === window || (holder as? WKWebView)?.url?.scheme == HostedPage.Kind.marks.scheme
        }
    }

    private extension NSView {
        var place: CGRect { convert(bounds, to: nil) }

        /// A window can show the marks of two canvases, so the place counts too.
        func page(of scheme: String, at place: CGRect) -> WKWebView? {
            if let view = self as? WKWebView, view.url?.scheme == scheme, view.place.intersects(place) {
                return view
            }
            for subview in subviews {
                if let found = subview.page(of: scheme, at: place) {
                    return found
                }
            }
            return nil
        }
    }
#endif
