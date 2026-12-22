#if os(macOS)
    import AppKit
    import GhosttyTerminal
    import SwiftUI
    import Synchronization

    public extension TerminalRendererSession {
        func acceptsInput(from target: NSView) -> Bool {
            guard let view = target as? TerminalRendererHostedView else { return false }
            return view.owner === self && view.allowsInput
        }
    }

    @MainActor
    public struct TerminalRendererView: View {
        @ObservedObject private var session: TerminalRendererSession
        private let sessionName: String
        private let accessibilityIdentifier: String
        private let shouldFocus: Bool
        private let focusRequest: Int
        private let takesFocus: Bool
        private let allowsFocus: Bool
        private let allowsInput: Bool
        private let asksBeforeClipboardRead: Bool
        private let otherComputer: String?
        private let isSurfaceVisible: Bool
        private let onFocus: () -> Void
        private let onFocusChange: (Bool) -> Void
        private let registerFocusRevoker: (TerminalFocusRevoker?) -> Void

        public init(
            session: TerminalRendererSession,
            sessionName: String,
            accessibilityIdentifier: String,
            shouldFocus: Bool,
            focusRequest: Int = 0,
            takesFocus: Bool = true,
            allowsFocus: Bool,
            allowsInput: Bool,
            asksBeforeClipboardRead: Bool = true,
            otherComputer: String? = nil,
            isSurfaceVisible: Bool,
            onFocus: @escaping () -> Void,
            onFocusChange: @escaping (Bool) -> Void,
            registerFocusRevoker: @escaping (TerminalFocusRevoker?) -> Void = { _ in },
        ) {
            _session = ObservedObject(wrappedValue: session)
            self.sessionName = sessionName
            self.accessibilityIdentifier = accessibilityIdentifier
            self.shouldFocus = shouldFocus
            self.focusRequest = focusRequest
            self.takesFocus = takesFocus
            self.allowsFocus = allowsFocus
            self.allowsInput = allowsInput
            self.asksBeforeClipboardRead = asksBeforeClipboardRead
            self.otherComputer = otherComputer
            self.isSurfaceVisible = isSurfaceVisible
            self.onFocus = onFocus
            self.onFocusChange = onFocusChange
            self.registerFocusRevoker = registerFocusRevoker
        }

        public var body: some View {
            TerminalRendererRepresentable(
                session: session,
                sessionName: sessionName,
                accessibilityIdentifier: accessibilityIdentifier,
                shouldFocus: shouldFocus,
                focusRequest: focusRequest,
                takesFocus: takesFocus,
                allowsFocus: allowsFocus,
                allowsInput: allowsInput,
                asksBeforeClipboardRead: asksBeforeClipboardRead,
                otherComputer: otherComputer,
                isSurfaceVisible: isSurfaceVisible,
                onFocus: onFocus,
                onFocusChange: onFocusChange,
                registerFocusRevoker: registerFocusRevoker,
            )
        }
    }

    @MainActor
    final class TerminalRendererHostedView: TerminalView {
        weak var owner: TerminalRendererSession?
        var registeredFocusRevoker: ((TerminalFocusRevoker?) -> Void)?
        let delegateProxy = TerminalRendererDelegateProxy()
        var requestedFocus = false
        var focusRequest = 0
        var takesFocus = true
        var allowsFocus = true
        var allowsInput = true
        var viewportText: (() -> String?)?
        var viewportDidPotentiallyChange: (() -> Void)?
        weak var accessibilityUpdateSession: TerminalRendererSession?
        var accessibilityUpdateToken: UUID?
        private var accessibilityViewportText = ""
        private var isReadOnlySelectionDrag = false
        private var runtimeRejectedFocus = false
        var clipboardQuestion: TerminalClipboardQuestion?
        private var keyOfferedToMenu: NSEvent?

        override func viewDidMoveToWindow() {
            super.viewDidMoveToWindow()
            guard requestedFocus,
                  takesFocus,
                  canSynchronizeRequestedFocus,
                  allowsFocus,
                  let window,
                  window.firstResponder !== self
            else { return }
            window.makeFirstResponder(self)
        }

        override func becomeFirstResponder() -> Bool {
            guard allowsFocus else { return false }
            runtimeRejectedFocus = false
            return super.becomeFirstResponder()
        }

        func presentClipboardQuestion(sessionName: String, question: TerminalClipboardQuestion) {
            guard let window, window.attachedSheet == nil else { return question.answer(false) }
            let alert = NSAlert()
            alert.messageText = String(localized: "Let a program read your clipboard?", bundle: .module)
            alert.informativeText = String(localized: "A program in \(sessionName) asks for the text that you copied.", bundle: .module)
            alert.addButton(withTitle: String(localized: "Don't Allow", bundle: .module))
            alert.addButton(withTitle: String(localized: "Allow", bundle: .module))
            question.dismiss = { [weak sheet = alert.window] in
                if let sheet { sheet.sheetParent?.endSheet(sheet) }
            }
            alert.beginSheetModal(for: window) { response in
                question.answer(response == .alertSecondButtonReturn)
            }
        }

        func revokeNativeFocus() {
            runtimeRejectedFocus = true
            if window?.firstResponder === self {
                window?.makeFirstResponder(nil)
            }
        }

        func resetDetachedState() {
            requestedFocus = false
            isReadOnlySelectionDrag = false
            runtimeRejectedFocus = false
        }

        var canSynchronizeRequestedFocus: Bool {
            !runtimeRejectedFocus
        }

        override func accessibilityValue() -> Any? {
            refreshAccessibilityViewport(postNotification: false)
            return accessibilityViewportText
        }

        override func accessibilityVisibleCharacterRange() -> NSRange {
            refreshAccessibilityViewport(postNotification: false)
            return NSRange(location: 0, length: accessibilityViewportText.utf16.count)
        }

        override func accessibilityNumberOfCharacters() -> Int {
            refreshAccessibilityViewport(postNotification: false)
            return accessibilityViewportText.utf16.count
        }

        override func accessibilityString(for range: NSRange) -> String? {
            refreshAccessibilityViewport(postNotification: false)
            let text = accessibilityViewportText as NSString
            guard range.location != NSNotFound,
                  range.location <= text.length,
                  range.length <= text.length - range.location
            else { return nil }
            return text.substring(with: range)
        }

        @discardableResult
        func refreshAccessibilityViewport(
            postNotification: Bool = true,
        ) -> Bool {
            let text = viewportText?() ?? ""
            guard text != accessibilityViewportText else { return false }
            accessibilityViewportText = text
            if postNotification {
                NSAccessibility.post(element: self, notification: .valueChanged)
            }
            return true
        }

        override func performKeyEquivalent(with event: NSEvent) -> Bool {
            guard window?.firstResponder === self else { return false }
            if event.modifierFlags.contains(.command) {
                keyOfferedToMenu = event
                defer { keyOfferedToMenu = nil }
                if NSApp.mainMenu?.performKeyEquivalent(with: event) == true {
                    return true
                }
            }
            return super.performKeyEquivalent(with: event)
        }

        override func copy(_: Any?) {
            if !copySelectedTextToPasteboard(), let keyOfferedToMenu {
                keyDown(with: keyOfferedToMenu)
            }
        }

        override func tryToPerform(_ action: Selector, with object: Any?) -> Bool {
            if !allowsInput, action == NSSelectorFromString("paste:") {
                return true
            }
            return super.tryToPerform(action, with: object)
        }

        override func keyDown(with event: NSEvent) {
            guard allowsInput else { return }
            super.keyDown(with: event)
            viewportDidPotentiallyChange?()
        }

        override func keyUp(with event: NSEvent) {
            guard allowsInput else { return }
            super.keyUp(with: event)
        }

        override func flagsChanged(with event: NSEvent) {
            guard allowsInput else { return }
            super.flagsChanged(with: event)
        }

        override func doCommand(by selector: Selector) {
            guard allowsInput else { return }
            super.doCommand(by: selector)
            viewportDidPotentiallyChange?()
        }

        override func insertText(_ string: Any, replacementRange: NSRange) {
            guard allowsInput else { return }
            super.insertText(string, replacementRange: replacementRange)
            viewportDidPotentiallyChange?()
        }

        override func setMarkedText(
            _ string: Any,
            selectedRange: NSRange,
            replacementRange: NSRange,
        ) {
            guard allowsInput else { return }
            super.setMarkedText(
                string,
                selectedRange: selectedRange,
                replacementRange: replacementRange,
            )
            viewportDidPotentiallyChange?()
        }

        override func mouseDown(with event: NSEvent) {
            guard allowsInput else {
                isReadOnlySelectionDrag = true
                super.mouseDown(with: selectionEvent(from: event))
                return
            }
            super.mouseDown(with: event)
        }

        override func mouseUp(with event: NSEvent) {
            guard allowsInput else {
                defer { isReadOnlySelectionDrag = false }
                guard isReadOnlySelectionDrag else { return }
                super.mouseUp(with: selectionEvent(from: event))
                return
            }
            super.mouseUp(with: event)
        }

        override func rightMouseDown(with event: NSEvent) {
            guard allowsInput else {
                if let menu = selectionContextMenu() {
                    NSMenu.popUpContextMenu(menu, with: event, for: self)
                }
                return
            }
            super.rightMouseDown(with: event)
        }

        override func rightMouseUp(with event: NSEvent) {
            guard allowsInput else { return }
            super.rightMouseUp(with: event)
        }

        override func menu(for event: NSEvent) -> NSMenu? {
            guard allowsInput else { return selectionContextMenu() }
            return super.menu(for: event)
        }

        override func otherMouseDown(with event: NSEvent) {
            guard allowsInput else { return }
            super.otherMouseDown(with: event)
        }

        override func otherMouseUp(with event: NSEvent) {
            guard allowsInput else { return }
            super.otherMouseUp(with: event)
        }

        override func mouseMoved(with event: NSEvent) {
            guard allowsInput else { return }
            super.mouseMoved(with: event)
        }

        override func mouseDragged(with event: NSEvent) {
            guard allowsInput else {
                guard isReadOnlySelectionDrag else { return }

                allowsInput = true
                defer { allowsInput = false }
                super.mouseDragged(with: selectionEvent(from: event))
                return
            }
            super.mouseDragged(with: event)
        }

        override func scrollWheel(with event: NSEvent) {
            super.scrollWheel(with: event)
            viewportDidPotentiallyChange?()
        }

        override func rightMouseDragged(with event: NSEvent) {
            guard allowsInput else { return }
            super.rightMouseDragged(with: event)
        }

        override func otherMouseDragged(with event: NSEvent) {
            guard allowsInput else { return }
            super.otherMouseDragged(with: event)
        }

        private func selectionEvent(from event: NSEvent) -> NSEvent {
            guard let translated = NSEvent.mouseEvent(
                with: event.type,
                location: event.locationInWindow,
                modifierFlags: event.modifierFlags.union(.shift),
                timestamp: event.timestamp,
                windowNumber: event.windowNumber,
                context: nil,
                eventNumber: event.eventNumber,
                clickCount: event.clickCount,
                pressure: event.pressure,
            ) else {
                return event
            }
            return translated
        }
    }

    @MainActor
    private struct TerminalRendererRepresentable: NSViewRepresentable {
        @ObservedObject var session: TerminalRendererSession
        let sessionName: String
        let accessibilityIdentifier: String
        let shouldFocus: Bool
        /// A new number asks for the keyboard again, though the terminal was to have it already.
        let focusRequest: Int
        /// False while the person writes somewhere else. A click still gives the terminal the keyboard.
        let takesFocus: Bool
        let allowsFocus: Bool
        let allowsInput: Bool
        let asksBeforeClipboardRead: Bool
        let otherComputer: String?
        let isSurfaceVisible: Bool
        let onFocus: () -> Void
        let onFocusChange: (Bool) -> Void
        let registerFocusRevoker: (TerminalFocusRevoker?) -> Void

        func makeNSView(context _: Context) -> TerminalRendererHostedView {
            ScreenReader.follow()
            let view = session.takeLeftView() ?? TerminalRendererHostedView(frame: .zero)
            view.delegateProxy.beginViewUpdate()
            configure(view)
            synchronizeFocus(view)
            view.delegateProxy.endViewUpdate()
            return view
        }

        func updateNSView(_ view: TerminalRendererHostedView, context _: Context) {
            view.delegateProxy.beginViewUpdate()
            configure(view)
            synchronizeFocus(view)
            view.delegateProxy.endViewUpdate()
        }

        static func dismantleNSView(_ view: TerminalRendererHostedView, coordinator _: ()) {
            view.onFocusChange = nil
            view.viewportText = nil
            view.viewportDidPotentiallyChange = nil
            cancelAccessibilityUpdates(for: view)
            view.registeredFocusRevoker?(nil)
            view.registeredFocusRevoker = nil
            view.delegateProxy.target = nil
            view.delegateProxy.viewportDidResize = nil
            view.disconnectClipboard()
            view.delegateProxy.filesPasted = nil
            view.delegateProxy.picturePasted = nil
            view.takesDrops = false
            view.delegateProxy.linkReviewRequested = nil
            if view.window?.firstResponder === view {
                view.window?.makeFirstResponder(nil)
            }
            view.resetDetachedState()
            view.delegate = nil
            let owner = view.owner
            owner?.unmountView(view)
            if let owner, owner.isDetached, view.showsSession {
                view.setSurfaceVisible(false)
                owner.keep(view)
            } else {
                let wasShown = view.showsSession
                view.tearDownSurface()
                if wasShown, let owner {
                    owner.notifySurfaceEvicted()
                }
            }
        }

        private func configure(_ view: TerminalRendererHostedView) {
            if view.owner !== session {
                view.disconnectClipboard()
                view.owner?.unmountView(view)
            }
            view.owner = session
            session.mountView(view)
            view.allowsFocus = allowsFocus
            view.allowsInput = allowsInput
            view.setSurfaceVisible(isSurfaceVisible)
            view.delegateProxy.target = session.viewState
            view.delegateProxy.viewportDidResize = { session.signalAccessibilityViewportChange() }
            view.configureClipboard(sessionName: sessionName, ask: asksBeforeClipboardRead)
            view.delegateProxy.otherComputer = otherComputer
            view.delegateProxy.filesPasted = allowsInput ? session.pasteFiles : nil
            view.delegateProxy.picturePasted = allowsInput ? session.pastePicture : nil
            view.takesDrops = allowsInput
            view.delegateProxy.linkReviewRequested = { [weak view] link in
                view?.review(link)
            }
            if view.delegate !== view.delegateProxy {
                view.delegate = view.delegateProxy
            }
            view.configuration = session.viewState.configuration
            if view.controller !== session.viewState.controller {
                view.controller = session.viewState.controller
            }
            view.onFocusChange = { focused in
                onFocusChange(focused)
                if focused {
                    onFocus()
                }
            }
            view.viewportText = { session.readViewportText() }
            view.viewportDidPotentiallyChange = {
                session.signalAccessibilityViewportChange()
            }
            if view.accessibilityUpdateSession !== session {
                Self.cancelAccessibilityUpdates(for: view)
                view.accessibilityUpdateSession = session
                view.accessibilityUpdateToken = session.registerAccessibilityUpdateHandler { [weak view] in
                    view?.refreshAccessibilityViewport() == true
                }
            }
            if TerminalAccessibilityUpdateRelay.screenReaderRuns.load(ordering: .relaxed) {
                view.refreshAccessibilityViewport()
            }
            view.registeredFocusRevoker = registerFocusRevoker
            registerFocusRevoker { [weak view] in
                view?.revokeNativeFocus()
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
        }

        private static func cancelAccessibilityUpdates(
            for view: TerminalRendererHostedView,
        ) {
            if let session = view.accessibilityUpdateSession,
               let token = view.accessibilityUpdateToken
            {
                session.unregisterAccessibilityUpdateHandler(token)
            }
            view.accessibilityUpdateSession = nil
            view.accessibilityUpdateToken = nil
        }

        private func synchronizeFocus(_ view: TerminalRendererHostedView) {
            let focusChanged = view.requestedFocus != shouldFocus || view.focusRequest != focusRequest
                || (view.takesFocus && !takesFocus)
            view.requestedFocus = shouldFocus
            view.focusRequest = focusRequest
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
                if shouldFocus, view.takesFocus, view.canSynchronizeRequestedFocus {
                    if window.firstResponder !== view {
                        window.makeFirstResponder(view)
                    }
                } else if window.firstResponder === view {
                    window.makeFirstResponder(nil)
                }
            }
        }
    }

    @MainActor
    enum ScreenReader {
        private static var watch: NSKeyValueObservation?

        static func follow() {
            guard watch == nil else { return }
            watch = NSWorkspace.shared.observe(\.isVoiceOverEnabled, options: [.initial, .new]) { workspace, _ in
                TerminalAccessibilityUpdateRelay.screenReaderRuns.store(workspace.isVoiceOverEnabled, ordering: .relaxed)
            }
        }
    }
#endif
