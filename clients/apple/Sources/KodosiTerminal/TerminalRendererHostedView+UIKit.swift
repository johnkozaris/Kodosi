#if os(iOS)
    import GhosttyTerminal
    import UIKit

    extension TerminalRendererHostedView {
        /// Its window lets the view go. The session keeps it for a while, if it still shows the terminal.
        func leave() {
            onFocusChange = nil
            onTap = nil
            onCursorRowChange = nil
            onScreenChange = nil
            cancelClipboardQuestion()
            takesDrops = false
            if isFirstResponder { resignFirstResponder() }
            requestedFocus = false
            delegate = nil
            owner?.unmount(self)
            if let owner, showsSession {
                owner.keep(self)
            } else {
                tearDownSurface()
            }
        }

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

        func present(_ question: TerminalClipboardQuestion) {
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
        override public func becomeFirstResponder() -> Bool {
            guard allowsFocus else { return false }
            return super.becomeFirstResponder()
        }

        /// SwiftUI can ask for the keyboard before the view is in its window.
        override public func didMoveToWindow() {
            super.didMoveToWindow()
            takeRequestedFocus()
        }

        func takeRequestedFocus() {
            Task { [weak self] in
                await Task.yield()
                guard let self, requestedFocus, window != nil, !isFirstResponder else { return }
                becomeFirstResponder()
            }
        }
    }

    @MainActor
    final class TapAlongside: NSObject, UIGestureRecognizerDelegate {
        func gestureRecognizer(_: UIGestureRecognizer, shouldRecognizeSimultaneouslyWith _: UIGestureRecognizer) -> Bool {
            true
        }

        func gestureRecognizer(_: UIGestureRecognizer, shouldRequireFailureOf other: UIGestureRecognizer) -> Bool {
            other is UILongPressGestureRecognizer
        }
    }
#endif
