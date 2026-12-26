#if os(macOS)
    import AppKit
    import KodosiBridge
    import SwiftUI

    /// SwiftUI can propose several widths per edit. Measuring must not rewrap or scroll the live editor.
    @MainActor
    final class ComposerMeasurement {
        private let container = NSTextContainer(size: .zero)

        convenience init(_ view: NSTextView) {
            self.init(view.textStorage)
        }

        init(_ storage: NSTextStorage?) {
            container.lineFragmentPadding = 0
            let layout = NSLayoutManager()
            layout.backgroundLayoutEnabled = false
            layout.addTextContainer(container)
            storage?.addLayoutManager(layout)
        }

        func height(width: CGFloat, lineHeight: CGFloat, lines: Int) -> CGFloat {
            let limit = ceil(lineHeight * CGFloat(lines))
            guard let text = container.layoutManager?.textStorage?.string else { return lineHeight }
            if text.utf8.count > 2048 { return limit }
            return min(limit, max(lineHeight, height(width: width, lines: lines)))
        }

        func height(width: CGFloat, lines: Int = 0) -> CGFloat {
            guard let layout = layout(width: width, lines: lines) else { return 0 }
            let bottom = max(layout.usedRect(for: container).maxY, layout.extraLineFragmentRect.maxY)
            return ceil(bottom)
        }

        func lineMiddle(at character: Int, width: CGFloat) -> CGFloat {
            guard let layout = layout(width: width, lines: 0) else { return 0 }
            let glyph = layout.glyphIndexForCharacter(at: character)
            return layout.lineFragmentUsedRect(forGlyphAt: glyph, effectiveRange: nil).midY
        }

        private func layout(width: CGFloat, lines: Int) -> NSLayoutManager? {
            guard let layout = container.layoutManager else { return nil }
            let size = NSSize(width: min(width, .greatestFiniteMagnitude), height: .greatestFiniteMagnitude)
            if container.containerSize != size { container.containerSize = size }
            container.maximumNumberOfLines = lines
            layout.ensureLayout(for: container)
            return layout
        }
    }

    public final class ComposerScrollView: NSScrollView {
        let textView = ComposerTextView(usingTextLayoutManager: false)
        private var lastMeasuredHeight: CGFloat = 0
        private var pendingWidthSync = false
        private var pendingRemeasure = false
        private var pendingFocus = false

        override init(frame frameRect: NSRect) {
            super.init(frame: frameRect)
            drawsBackground = false
            borderType = .noBorder
            hasHorizontalScroller = false
            hasVerticalScroller = true
            autohidesScrollers = true
            scrollerStyle = .overlay
            textView.autoresizingMask = [.width]
            documentView = textView
        }

        @available(*, unavailable)
        required init?(coder _: NSCoder) {
            fatalError("init(coder:) has not been implemented")
        }

        override public func viewDidMoveToWindow() {
            super.viewDidMoveToWindow()
            if pendingFocus, window != nil {
                applyPendingFocus()
            }
        }

        func requestFocusWhenAttached() {
            pendingFocus = true
            if window != nil {
                applyPendingFocus()
            }
        }

        func cancelPendingFocus() {
            pendingFocus = false
        }

        private func applyPendingFocus() {
            DispatchQueue.main.async { [weak self] in
                guard let self, pendingFocus, textView.isEditable, let window else { return }
                pendingFocus = false
                if window.firstResponder !== textView {
                    window.makeFirstResponder(textView)
                }
            }
        }

        func scheduleLayoutSync(remeasure: Bool) {
            if remeasure {
                pendingRemeasure = true
            }
            guard !pendingWidthSync else { return }
            pendingWidthSync = true
            DispatchQueue.main.async { [weak self] in
                guard let self else { return }
                let shouldRemeasure = pendingRemeasure
                pendingWidthSync = false
                pendingRemeasure = false
                syncDocumentWidth()
                if shouldRemeasure {
                    if needsSwiftUIRemeasure() {
                        invalidateIntrinsicContentSize()
                    }
                    textView.scrollRangeToVisible(textView.selectedRange())
                }
            }
        }

        override public func layout() {
            super.layout()
            let width = contentSize.width
            guard width > 0 else { return }
            let needsResize = abs(textView.frame.width - width) > 0.5
                || textView.frame.height < contentSize.height
                || (textView.textContainer.map { abs($0.containerSize.width - textView.wrapWidth(width)) > 0.5 } ?? false)
            if needsResize {
                scheduleLayoutSync(remeasure: false)
            }
        }

        func needsSwiftUIRemeasure() -> Bool {
            let width = max(40, contentSize.width)
            let next = textView.measuredHeight(forWidth: width)
            if abs(next - lastMeasuredHeight) > 0.5 {
                lastMeasuredHeight = next
                return true
            }
            return false
        }

        func syncDocumentWidth() {
            if scrollerStyle != .overlay {
                scrollerStyle = .overlay
            }
            let width = contentSize.width
            guard width > 0 else { return }
            if abs(textView.frame.width - width) > 0.5 || textView.frame.height < contentSize.height {
                let height = max(textView.frame.height, contentSize.height)
                textView.frame = NSRect(origin: .zero, size: NSSize(width: width, height: height))
            }
            let wrap = textView.wrapWidth(width)
            if let container = textView.textContainer, abs(container.containerSize.width - wrap) > 0.5 {
                container.containerSize = NSSize(width: wrap, height: .greatestFiniteMagnitude)
            }
        }
    }

    public final class ComposerTextView: NSTextView {
        private var maxLines = 8
        private var block: CommandCaret?
        var onFocusChange: ((Bool) -> Void)?
        weak var attachments: DraftAttachments?
        weak var chat: SessionChat?
        private(set) var keyModifiers: NSEvent.ModifierFlags = []

        override public func keyDown(with event: NSEvent) {
            // A replayed key can differ from NSApp.currentEvent.
            let previous = keyModifiers
            keyModifiers = event.modifierFlags
            defer { keyModifiers = previous }
            super.keyDown(with: event)
        }

        /// What a person types now goes into the box of this chat.
        public func types(in chat: SessionChat) -> Bool {
            ownsKeyboard && self.chat === chat
        }

        var ownsKeyboard: Bool {
            guard isEditable, !isHiddenOrHasHiddenAncestor, let window else { return false }
            return window.isKeyWindow && window.firstResponder === self
        }

        override public func paste(_ sender: Any?) {
            guard ownsKeyboard else { return }
            super.paste(sender)
        }

        override public var readablePasteboardTypes: [NSPasteboard.PasteboardType] {
            guard isEditable, attachments != nil else { return super.readablePasteboardTypes }
            return [.fileURL] + super.readablePasteboardTypes + DraftAttachments.pictureTypes
        }

        override public func readSelection(from board: NSPasteboard, type: NSPasteboard.PasteboardType) -> Bool {
            if type == .fileURL || DraftAttachments.pictureTypes.contains(type) {
                guard ownsKeyboard else { return false }
                return attach(from: board)
            }
            return super.readSelection(from: board, type: type)
        }

        override public func performDragOperation(_ sender: any NSDraggingInfo) -> Bool {
            // A drop targets the field under the pointer, even in a window without keyboard focus.
            attach(from: sender.draggingPasteboard) || super.performDragOperation(sender)
        }

        private func attach(from board: NSPasteboard) -> Bool {
            isSelectable && !isHiddenOrHasHiddenAncestor && attachments?.attach(from: board) == true
        }

        var placeholder = "" {
            didSet {
                if placeholder != oldValue {
                    needsDisplay = true
                }
            }
        }

        var placeholderColor = NSColor.secondaryLabelColor {
            didSet {
                if placeholderColor != oldValue {
                    needsDisplay = true
                }
            }
        }

        private var fittedFont: NSFont?
        private var lineHeight: CGFloat = 18

        private lazy var measurement = ComposerMeasurement(self)

        func fit(_ theme: AppTheme, style: ComposerTextField.Style, maxLines: Int) {
            self.maxLines = maxLines
            let command = style == .command
            let next = command ? ComposerTextField.commandFont(theme) : KodosiFont.native(theme.appFont, size: theme.scaled(14), weight: .regular)
            if command {
                if block == nil || fittedFont != next { block = CommandCaret(font: next) }
                block?.update(theme, view: self)
            } else {
                block?.stop()
                block = nil
            }
            insertionPointColor = command ? .clear : NSColor(theme.colors.accent)
            guard next != fittedFont else { return }
            fittedFont = next
            font = next
            let height = layoutManager?.defaultLineHeight(for: next) ?? next.pointSize * 1.3
            lineHeight = style == .message ? max(16, ceil(height)) : height
            let inset = style == .message ? 0 : max(0, (theme.scaled(ComposerTextField.launcherRowHeight) - height) / 2)
            textContainerInset = NSSize(width: 0, height: inset)
            typingAttributes = [.font: next, .foregroundColor: NSColor(theme.colors.ink)]
            needsDisplay = true
        }

        func wrapWidth(_ width: CGFloat) -> CGFloat {
            guard let block else { return width }
            return max(block.width, width - block.width)
        }

        func wakeCaret() {
            block?.wake(self)
            needsDisplay = true
        }

        var minimumHeight: CGFloat {
            lineHeight + textContainerInset.height * 2
        }

        override public func scrollToVisible(_ rect: NSRect) -> Bool {
            guard let scroll = enclosingScrollView, frame.height > scroll.contentSize.height else { return false }
            return super.scrollToVisible(rect)
        }

        func measuredHeight(forWidth width: CGFloat) -> CGFloat {
            measurement.height(width: wrapWidth(width), lineHeight: lineHeight, lines: maxLines) + textContainerInset.height * 2
        }

        override public func becomeFirstResponder() -> Bool {
            let ok = super.becomeFirstResponder()
            if ok {
                block?.wake(self)
                onFocusChange?(true)
            }
            return ok
        }

        override public func resignFirstResponder() -> Bool {
            let ok = super.resignFirstResponder()
            if ok {
                block?.stop()
                needsDisplay = true
                onFocusChange?(false)
            }
            return ok
        }

        override public func viewDidMoveToWindow() {
            super.viewDidMoveToWindow()
            if window == nil { block?.stop() }
        }

        override public func setSelectedRanges(_ ranges: [NSValue], affinity: NSSelectionAffinity, stillSelecting: Bool) {
            super.setSelectedRanges(ranges, affinity: affinity, stillSelecting: stillSelecting)
            block?.wake(self)
        }

        override public func draw(_ dirtyRect: NSRect) {
            super.draw(dirtyRect)
            if string.isEmpty, !placeholder.isEmpty {
                // Beside the caret, which would cover the first letter.
                let origin = NSPoint(x: textContainerOrigin.x + 2, y: textContainerOrigin.y)
                let font = fittedFont ?? font ?? NSFont.systemFont(ofSize: 14)
                (placeholder as NSString).draw(at: origin, withAttributes: [.font: font, .foregroundColor: placeholderColor])
            }
            block?.draw(in: self, height: lineHeight)
        }
    }
#endif
