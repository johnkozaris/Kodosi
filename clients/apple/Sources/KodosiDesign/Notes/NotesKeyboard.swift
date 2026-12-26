#if os(macOS)
    import AppKit
    import SwiftUI
    import WebKit

    /// Gives the keyboard to the page as soon as it takes input.
    struct NotesKeyboard: NSViewRepresentable {
        let given: Bool

        func makeNSView(context _: Context) -> Probe {
            Probe()
        }

        func updateNSView(_ probe: Probe, context _: Context) {
            probe.give(given)
        }

        final class Probe: NSView {
            private var given = false

            func give(_ given: Bool) {
                guard given != self.given else { return }
                self.given = given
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
                guard given, let window, let page = window.contentView?.notesWebView,
                      (window.firstResponder as? NSView)?.isDescendant(of: page) != true
                else { return }
                window.makeFirstResponder(page)
            }
        }
    }

    private extension NSView {
        var notesWebView: WKWebView? {
            if let view = self as? WKWebView, view.url?.scheme == HostedPage.Kind.notes.scheme {
                return view
            }
            for subview in subviews {
                if let found = subview.notesWebView {
                    return found
                }
            }
            return nil
        }
    }
#endif
