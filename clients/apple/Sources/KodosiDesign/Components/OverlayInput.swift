#if os(macOS)
    import AppKit
    import SwiftUI

    public extension View {
        func onSheetEscape(_ dismiss: @escaping () -> Void) -> some View {
            background {
                OverlayInput(layer: .sheet) { _ in
                    dismiss()
                    return true
                }
            }
        }
    }

    public extension NSWindow {
        var hasKodosiOverlay: Bool { OverlayInput.Probe.top(in: self) != nil }
    }

    /// The responder may still be a terminal under the overlay, so route its input before AppKit dispatch.
    struct OverlayInput: NSViewRepresentable {
        enum Layer: Int { case picture, sheet, popover }
        let layer: Layer
        var enabled = true
        let handle: (NSEvent) -> Bool

        func makeNSView(context _: Context) -> Probe {
            let view = Probe()
            view.input = self
            return view
        }

        func updateNSView(_ view: Probe, context _: Context) {
            view.input = self
        }

        static func dismantleNSView(_ view: Probe, coordinator _: ()) {
            view.detach()
            view.input = nil
        }

        final class Probe: NSView {
            private struct Entry { weak var view: Probe? }
            private static var active: [Entry] = []
            private static var monitor: Any?
            var input: OverlayInput?

            static func top(in window: NSWindow) -> OverlayInput? {
                active.reversed().lazy.compactMap { entry -> OverlayInput? in
                    guard let view = entry.view, view.window === window, let input = view.input, input.enabled else { return nil }
                    return input
                }.max { $0.layer.rawValue < $1.layer.rawValue }
            }

            override func hitTest(_: NSPoint) -> NSView? { nil }

            override func viewDidMoveToWindow() {
                super.viewDidMoveToWindow()
                detach()
                guard let window, let input else { return }
                if input.layer == .picture, window.firstResponder is NSText {
                    window.makeFirstResponder(nil)
                }
                Self.active.append(Entry(view: self))
                guard Self.monitor == nil else { return }
                Self.monitor = NSEvent.addLocalMonitorForEvents(matching: [.keyDown, .scrollWheel, .smartMagnify]) { event in
                    guard let window = event.window, !window.isSheet, NSApp.modalWindow == nil,
                          let top = Probe.top(in: window), top.layer == .picture || (event.type == .keyDown && event.keyCode == 53)
                    else { return event }
                    return top.handle(event) ? nil : event
                }
            }

            func detach() {
                Self.active.removeAll { $0.view == nil || $0.view === self }
                if Self.active.isEmpty, let monitor = Self.monitor {
                    NSEvent.removeMonitor(monitor)
                    Self.monitor = nil
                }
            }
        }
    }
#endif
