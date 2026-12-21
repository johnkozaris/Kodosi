#if os(iOS)
    import GhosttyTerminal
    import SwiftUI
    import UIKit

    @MainActor
    public struct TerminalRendererView: View {
        @ObservedObject private var session: TerminalRendererSession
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
            session: TerminalRendererSession,
            viewportHeight: CGFloat,
            sessionName: String,
            accessibilityIdentifier: String,
            shouldFocus: Bool,
            allowsFocus: Bool,
            allowsInput: Bool,
            asksBeforeClipboardRead: Bool = true,
            otherComputer: String? = nil,
            isSurfaceVisible: Bool,
            onFocusChange: @escaping (Bool) -> Void,
            onTap: @escaping () -> Void,
        ) {
            _session = ObservedObject(wrappedValue: session)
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

        public var body: some View {
            TerminalRendererRepresentable(
                session: session,
                viewportHeight: viewportHeight,
                sessionName: sessionName,
                accessibilityIdentifier: accessibilityIdentifier,
                shouldFocus: shouldFocus,
                allowsFocus: allowsFocus,
                allowsInput: allowsInput,
                asksBeforeClipboardRead: asksBeforeClipboardRead,
                otherComputer: otherComputer,
                isSurfaceVisible: isSurfaceVisible,
                onFocusChange: onFocusChange,
                onTap: onTap,
            )
        }
    }

    @MainActor
    final class TerminalRendererHostedView: UITerminalView {
        let delegateProxy = TerminalRendererDelegateProxy()
        weak var owner: TerminalRendererSession?
        var allowsFocus = true
        var allowsInput = true
        var requestedFocus = false
        var onTap: (() -> Void)?
        private let alongside = TapAlongside()
        var clipboardQuestion: TerminalClipboardQuestion?

        func hearTaps() {
            let tap = UITapGestureRecognizer(target: self, action: #selector(tapped))
            tap.allowedTouchTypes = [NSNumber(value: UITouch.TouchType.direct.rawValue)]
            tap.cancelsTouchesInView = false
            tap.delegate = alongside
            addGestureRecognizer(tap)
        }

        @objc private func tapped() {
            onTap?()
        }

        func presentClipboardQuestion(sessionName: String, question: TerminalClipboardQuestion) {
            guard var presenter = window?.rootViewController else {
                return question.answer(false)
            }
            while let presented = presenter.presentedViewController {
                presenter = presented
            }
            guard presenter.viewIfLoaded?.window != nil, !presenter.isBeingDismissed, !presenter.isBeingPresented,
                  !(presenter is UIAlertController) else { return question.answer(false) }
            let alert = UIAlertController(
                title: String(localized: "Let a program read your clipboard?", bundle: .module),
                message: String(localized: "A program in \(sessionName) asks for the text that you copied.", bundle: .module),
                preferredStyle: .alert,
            )
            alert.addAction(UIAlertAction(title: String(localized: "Don't Allow", bundle: .module), style: .cancel) { _ in
                question.answer(false)
            })
            alert.addAction(UIAlertAction(title: String(localized: "Allow", bundle: .module), style: .default) { _ in
                question.answer(true)
            })
            question.dismiss = { [weak alert] in alert?.dismiss(animated: false) }
            presenter.present(alert, animated: true)
            if alert.presentingViewController == nil { question.answer(false) }
        }

        @discardableResult
        override func becomeFirstResponder() -> Bool {
            guard allowsFocus else { return false }
            return super.becomeFirstResponder()
        }
    }

    @MainActor
    private final class TapAlongside: NSObject, UIGestureRecognizerDelegate {
        func gestureRecognizer(_: UIGestureRecognizer, shouldRecognizeSimultaneouslyWith _: UIGestureRecognizer) -> Bool {
            true
        }

        func gestureRecognizer(_: UIGestureRecognizer, shouldRequireFailureOf other: UIGestureRecognizer) -> Bool {
            other is UILongPressGestureRecognizer
        }
    }

    @MainActor
    private struct TerminalRendererRepresentable: UIViewRepresentable {
        @ObservedObject var session: TerminalRendererSession
        let viewportHeight: CGFloat
        let sessionName: String
        let accessibilityIdentifier: String
        let shouldFocus: Bool
        let allowsFocus: Bool
        let allowsInput: Bool
        let asksBeforeClipboardRead: Bool
        let otherComputer: String?
        let isSurfaceVisible: Bool
        let onFocusChange: (Bool) -> Void
        let onTap: () -> Void

        func makeUIView(context _: Context) -> TerminalRendererHostedView {
            let view = session.takeLeftView() ?? {
                let view = TerminalRendererHostedView(frame: .zero)
                view.hearTaps()
                return view
            }()
            view.delegateProxy.beginViewUpdate()
            configure(view)
            synchronizeFocus(view)
            view.delegateProxy.endViewUpdate()
            return view
        }

        func updateUIView(_ view: TerminalRendererHostedView, context _: Context) {
            view.delegateProxy.beginViewUpdate()
            configure(view)
            synchronizeFocus(view)
            view.delegateProxy.endViewUpdate()
        }

        static func dismantleUIView(_ view: TerminalRendererHostedView, coordinator _: ()) {
            view.onFocusChange = nil
            view.onTap = nil
            view.onCursorRowChange = nil
            view.onScreenChange = nil
            view.delegateProxy.target = nil
            view.delegateProxy.viewportDidResize = nil
            view.disconnectClipboard()
            if view.owner?.inputView === view { view.owner?.inputView = nil }
            view.delegateProxy.filesPasted = nil
            view.delegateProxy.picturePasted = nil
            view.takesDroppedFiles = false
            view.delegateProxy.linkReviewRequested = nil
            if view.isFirstResponder {
                view.resignFirstResponder()
            }
            view.requestedFocus = false
            view.delegate = nil
            if let owner = view.owner, view.showsSession {
                owner.keep(view)
            } else {
                view.tearDownSurface()
            }
        }

        private func configure(_ view: TerminalRendererHostedView) {
            if view.owner !== session {
                view.disconnectClipboard()
                if view.owner?.inputView === view { view.owner?.inputView = nil }
            }
            view.owner = session
            view.viewportHeight = viewportHeight
            session.setAllowsInput(allowsInput)
            session.inputView = view
            view.allowsFocus = allowsFocus
            view.allowsInput = allowsInput
            view.setSurfaceVisible(isSurfaceVisible)
            view.delegateProxy.target = session.viewState
            view.delegateProxy.viewportDidResize = nil
            view.configureClipboard(sessionName: sessionName, ask: asksBeforeClipboardRead)
            view.delegateProxy.otherComputer = otherComputer
            view.delegateProxy.filesPasted = allowsInput ? session.pasteFiles : nil
            view.delegateProxy.picturePasted = allowsInput ? session.pastePicture : nil
            view.takesDroppedFiles = allowsInput
            view.delegateProxy.linkReviewRequested = { [weak view] link in
                view?.review(link)
            }
            if view.delegate !== view.delegateProxy {
                view.delegate = view.delegateProxy
            }
            if view.controller !== session.viewState.controller {
                view.controller = session.viewState.controller
            }
            view.configuration = session.viewState.configuration
            view.onFocusChange = { focused in
                onFocusChange(focused)
            }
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
