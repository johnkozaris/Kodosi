#if os(macOS)
    import AppKit
    import GhosttyTerminal
    import SwiftUI
    import Synchronization

    @MainActor
    public struct TerminalRendererView: NSViewRepresentable {
        private let session: TerminalRendererSession
        private let options: TerminalSurfaceOptions
        private let sessionName: String
        private let accessibilityIdentifier: String
        private let shouldFocus: Bool
        private let focusRequest: Int
        private let picks: Int
        private let takesFocus: Bool
        private let allowsFocus: Bool
        private let allowsInput: Bool
        private let asksBeforeClipboardRead: Bool
        private let otherComputer: String?
        private let isSurfaceVisible: Bool
        private let onFocus: () -> Void
        private let onFocusChange: (_ focused: Bool, _ returning: Bool) -> Void

        /// A new `focusRequest` asks for the keyboard again, though the terminal was to have it already, and `onFocusChange`
        /// answers each one that it got. `takesFocus` is false while the person writes somewhere else. A click still gives the
        /// terminal the keyboard. `returning` says that the keyboard came back without a click or a new count of `picks`: something
        /// above the terminal closed, or the person came back into the app. `onFocus` runs when a terminal gets the keyboard that
        /// was not to have it, and at each click.
        public init(
            session: TerminalRendererSession, sessionName: String, accessibilityIdentifier: String,
            shouldFocus: Bool, focusRequest: Int, picks: Int, takesFocus: Bool, allowsFocus: Bool, allowsInput: Bool,
            asksBeforeClipboardRead: Bool, otherComputer: String?, isSurfaceVisible: Bool,
            onFocus: @escaping () -> Void, onFocusChange: @escaping (_ focused: Bool, _ returning: Bool) -> Void,
        ) {
            self.session = session
            options = session.options
            self.sessionName = sessionName
            self.accessibilityIdentifier = accessibilityIdentifier
            self.shouldFocus = shouldFocus
            self.focusRequest = focusRequest
            self.picks = picks
            self.takesFocus = takesFocus
            self.allowsFocus = allowsFocus
            self.allowsInput = allowsInput
            self.asksBeforeClipboardRead = asksBeforeClipboardRead
            self.otherComputer = otherComputer
            self.isSurfaceVisible = isSurfaceVisible
            self.onFocus = onFocus
            self.onFocusChange = onFocusChange
        }

        public func makeNSView(context _: Context) -> TerminalRendererHostedView {
            ScreenReader.follow()
            let view = session.takeLeftView() ?? TerminalRendererHostedView(frame: .zero)
            view.update { configure(view) }
            return view
        }

        public func updateNSView(_ view: TerminalRendererHostedView, context _: Context) {
            view.update { configure(view) }
        }

        public static func dismantleNSView(_ view: TerminalRendererHostedView, coordinator _: ()) {
            view.leave()
        }

        private func configure(_ view: TerminalRendererHostedView) {
            view.sessionName = sessionName
            view.otherComputer = otherComputer
            view.allowsFocus = allowsFocus
            view.asksBeforeClipboardRead = asksBeforeClipboardRead
            view.show(session, options: options, allowsInput: allowsInput, visible: isSurfaceVisible)
            view.onFocusChange = { [weak view] focused in
                let pressed = view?.isPressed == true
                onFocusChange(focused, !pressed && view?.isPicked != true)
                if focused, pressed || !shouldFocus {
                    onFocus()
                }
            }
            if ScreenReader.runs.load(ordering: .relaxed) {
                view.refreshAccessibilityViewport()
            }
            view.setAccessibilityElement(isSurfaceVisible)
            view.setAccessibilityHidden(!isSurfaceVisible)
            view.setAccessibilityRole(.textArea)
            view.setAccessibilityLabel(String(localized: "Terminal for \(sessionName)", bundle: .module))
            view.setAccessibilityHelp(
                allowsInput
                    ? String(localized: "Interactive terminal showing the visible output.", bundle: .module)
                    : String(localized: "Read-only terminal showing the visible output. You can review, select, and copy text.", bundle: .module),
            )
            view.setAccessibilityIdentifier(accessibilityIdentifier)
            if !allowsFocus, view.window?.firstResponder === view {
                view.window?.makeFirstResponder(nil)
            }
            synchronizeFocus(view)
        }

        private func synchronizeFocus(_ view: TerminalRendererHostedView) {
            let picked = view.picks != picks
            let focusChanged = view.requestedFocus != shouldFocus || view.focusRequest != focusRequest
                || (view.takesFocus && !takesFocus)
            view.requestedFocus = shouldFocus
            view.focusRequest = focusRequest
            view.picks = picks
            view.takesFocus = takesFocus
            guard focusChanged else { return }
            Task { [weak view] in
                await Task.yield()
                guard let view,
                      view.requestedFocus == shouldFocus,
                      let window = view.window
                else {
                    return
                }
                if shouldFocus, view.takesFocus {
                    view.isPicked = picked
                    defer { view.isPicked = false }
                    if window.firstResponder !== view {
                        window.makeFirstResponder(view)
                    } else {
                        onFocusChange(true, !picked)
                    }
                } else if window.firstResponder === view {
                    window.makeFirstResponder(nil)
                }
            }
        }
    }

    @MainActor
    enum ScreenReader {
        nonisolated static let runs = Atomic<Bool>(false)
        private static var watch: NSKeyValueObservation?

        static func follow() {
            guard watch == nil else { return }
            watch = NSWorkspace.shared.observe(\.isVoiceOverEnabled, options: [.initial, .new]) { workspace, _ in
                runs.store(workspace.isVoiceOverEnabled, ordering: .relaxed)
            }
        }
    }
#endif
