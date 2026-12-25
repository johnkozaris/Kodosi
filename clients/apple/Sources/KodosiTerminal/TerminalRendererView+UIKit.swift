#if os(iOS)
    import GhosttyTerminal
    import SwiftUI
    import UIKit

    @MainActor
    public struct TerminalRendererView: UIViewRepresentable {
        private let session: TerminalRendererSession
        private let options: TerminalSurfaceOptions
        private let viewportHeight: CGFloat
        private let sessionName: String
        private let accessibilityIdentifier: String
        private let shouldFocus: Bool
        private let allowsFocus: Bool
        private let allowsInput: Bool
        private let asksBeforeClipboardRead: Bool
        private let otherComputer: String?
        private let isSurfaceVisible: Bool
        private let onFocusChange: (Bool) -> Void
        private let onTap: () -> Void

        public init(
            session: TerminalRendererSession, viewportHeight: CGFloat, sessionName: String, accessibilityIdentifier: String,
            shouldFocus: Bool, allowsFocus: Bool, allowsInput: Bool, asksBeforeClipboardRead: Bool, otherComputer: String?,
            isSurfaceVisible: Bool, onFocusChange: @escaping (Bool) -> Void, onTap: @escaping () -> Void,
        ) {
            self.session = session
            options = session.options
            self.viewportHeight = viewportHeight
            self.sessionName = sessionName
            self.accessibilityIdentifier = accessibilityIdentifier
            self.shouldFocus = shouldFocus
            self.allowsFocus = allowsFocus
            self.allowsInput = allowsInput
            self.asksBeforeClipboardRead = asksBeforeClipboardRead
            self.otherComputer = otherComputer
            self.isSurfaceVisible = isSurfaceVisible
            self.onFocusChange = onFocusChange
            self.onTap = onTap
        }

        public func makeUIView(context _: Context) -> TerminalRendererHostedView {
            let view = session.takeLeftView() ?? {
                let view = TerminalRendererHostedView(frame: .zero)
                view.hearTaps()
                return view
            }()
            view.update { configure(view) }
            return view
        }

        public func updateUIView(_ view: TerminalRendererHostedView, context _: Context) {
            view.update { configure(view) }
        }

        public static func dismantleUIView(_ view: TerminalRendererHostedView, coordinator _: ()) {
            view.leave()
        }

        private func configure(_ view: TerminalRendererHostedView) {
            view.sessionName = sessionName
            view.otherComputer = otherComputer
            view.allowsFocus = allowsFocus
            view.asksBeforeClipboardRead = asksBeforeClipboardRead
            view.viewportHeight = viewportHeight
            view.show(session, options: options, allowsInput: allowsInput, visible: isSurfaceVisible)
            view.onFocusChange = onFocusChange
            view.onTap = onTap
            view.onCursorRowChange = { [weak cursor = session.cursor] row in
                cursor?.row = row
            }
            view.onScreenChange = { [weak cursor = session.cursor] in
                cursor?.screenRevision &+= 1
            }
            view.isAccessibilityElement = isSurfaceVisible
            view.accessibilityElementsHidden = !isSurfaceVisible
            view.accessibilityLabel = String(localized: "Terminal for \(sessionName)", bundle: .module)
            view.accessibilityHint = allowsInput
                ? String(localized: "Interactive terminal showing the visible output.", bundle: .module)
                : String(localized: "Read-only terminal showing the visible output.", bundle: .module)
            view.accessibilityIdentifier = accessibilityIdentifier
            if !allowsFocus, view.isFirstResponder {
                view.resignFirstResponder()
            }
            synchronizeFocus(view)
        }

        private func synchronizeFocus(_ view: TerminalRendererHostedView) {
            let focusChanged = view.requestedFocus != shouldFocus
            view.requestedFocus = shouldFocus
            guard focusChanged, shouldFocus else { return }
            Task { [weak view] in
                await Task.yield()
                guard let view, view.requestedFocus, view.window != nil, !view.isFirstResponder else { return }
                view.becomeFirstResponder()
            }
        }
    }
#endif
