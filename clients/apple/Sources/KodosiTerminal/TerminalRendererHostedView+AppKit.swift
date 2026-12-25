#if os(macOS)
    import AppKit
    import GhosttyTerminal

    public extension TerminalRendererSession {
        func acceptsInput(from target: NSView) -> Bool {
            guard let view = target as? TerminalRendererHostedView else { return false }
            return view.owner === self && view.allowsInput
        }

        /// One of its views has the keyboard, though it may take no keys now.
        var hasKeyboard: Bool {
            mountedViews.allObjects.contains { $0.window?.firstResponder === $0 }
        }

        /// One of its views has the keyboard of the window that the person uses.
        var hasKeyboardInUse: Bool {
            mountedViews.allObjects.contains { $0.window?.isKeyWindow == true && $0.window?.firstResponder === $0 }
        }
    }

    public extension TerminalRendererHostedView {
        /// Its window lets the view go. The session keeps it for a while, if it is the one that shows the terminal.
        internal func leave() {
            onFocusChange = nil
            cancelClipboardQuestion()
            takesDrops = false
            if window?.firstResponder === self { window?.makeFirstResponder(nil) }
            requestedFocus = false
            isReadOnlySelectionDrag = false
            delegate = nil
            owner?.unmount(self)
            let shown = showsSession
            if let owner, owner.isDetached, shown {
                setSurfaceVisible(false)
                owner.keep(self)
            } else {
                tearDownSurface()
                if shown { owner?.notifySurfaceEvicted() }
            }
        }

        override func viewDidMoveToWindow() {
            super.viewDidMoveToWindow()
            guard requestedFocus,
                  takesFocus,
                  allowsFocus,
                  let window,
                  window.firstResponder !== self
            else { return }
            window.makeFirstResponder(self)
        }

        /// The person presses the mouse in this terminal now.
        internal var isPressed: Bool {
            guard let event = NSApp.currentEvent, event.window === window,
                  [.leftMouseDown, .rightMouseDown, .otherMouseDown].contains(event.type) else { return false }
            return bounds.contains(convert(event.locationInWindow, from: nil))
        }

        override func becomeFirstResponder() -> Bool {
            allowsFocus && super.becomeFirstResponder()
        }

        internal func present(_ question: TerminalClipboardQuestion) {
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
        internal func refreshAccessibilityViewport(
            postNotification: Bool = true,
        ) -> Bool {
            let text = owner?.readViewportText() ?? ""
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
            owner?.wordsChanged()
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
            owner?.wordsChanged()
        }

        override func insertText(_ string: Any, replacementRange: NSRange) {
            guard allowsInput else { return }
            super.insertText(string, replacementRange: replacementRange)
            owner?.wordsChanged()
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
            owner?.wordsChanged()
        }

        override func mouseDown(with event: NSEvent) {
            // Another view may have the size since the terminal got the keyboard.
            if window?.firstResponder === self { onFocusChange?(true) }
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
            owner?.wordsChanged()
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
#endif
