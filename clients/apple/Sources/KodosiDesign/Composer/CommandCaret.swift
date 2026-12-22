#if os(macOS)
    import AppKit
    import SwiftUI

    /// The launcher's command line reserves a cell for its terminal-style insertion point.
    @MainActor
    final class CommandCaret {
        private var color = NSColor.systemOrange
        private var inverse = NSColor.textBackgroundColor
        private var blinks = false
        private var lit = true
        private var blinking: Task<Void, Never>?
        let width: CGFloat

        init(font: NSFont) {
            width = ("M" as NSString).size(withAttributes: [.font: font]).width
        }

        func update(_ theme: AppTheme, view: ComposerTextView) {
            color = NSColor(theme.colors.accent)
            inverse = NSColor(theme.colors.terminal)
            if blinks != theme.motion.loops {
                blinks = theme.motion.loops
                wake(view)
            }
        }

        func stop() {
            blinking?.cancel()
            blinking = nil
        }

        func wake(_ view: ComposerTextView) {
            stop()
            lit = true
            view.needsDisplay = true
            guard blinks, view.window?.firstResponder === view else { return }
            blinking = Task { [weak self, weak view] in
                try? await Task.sleep(for: .milliseconds(1100))
                while !Task.isCancelled, self != nil, view != nil {
                    self?.lit.toggle()
                    view?.needsDisplay = true
                    try? await Task.sleep(for: .milliseconds(self?.lit == true ? 560 : 440))
                }
            }
        }

        func draw(in view: ComposerTextView, height: CGFloat) {
            guard view.selectedRange().length == 0, let font = view.font else { return }
            let origin = view.textContainerOrigin
            let cell = CGSize(width: width, height: height)
            let location = view.selectedRange().location
            let text = view.string as NSString
            let caret = rect(in: view, cell: cell, location: location).offsetBy(dx: origin.x, dy: origin.y)
            guard view.window?.firstResponder === view else {
                color.withAlphaComponent(0.85).setStroke()
                let outline = NSBezierPath(roundedRect: caret.insetBy(dx: 1.25, dy: 1.75), xRadius: 1.5, yRadius: 1.5)
                outline.lineWidth = 1.5
                outline.stroke()
                return
            }
            guard lit else { return }
            color.setFill()
            NSBezierPath(roundedRect: caret.insetBy(dx: 0.5, dy: 1), xRadius: 1.5, yRadius: 1.5).fill()
            let under = location < text.length ? text.substring(with: text.rangeOfComposedCharacterSequence(at: location))
                : view.string.isEmpty ? view.placeholder.first.map(String.init) ?? "" : ""
            (under as NSString).draw(at: caret.origin, withAttributes: [.font: font, .foregroundColor: inverse])
        }

        private func rect(in view: ComposerTextView, cell: CGSize, location: Int) -> NSRect {
            guard let layout = view.layoutManager, let container = view.textContainer, layout.numberOfGlyphs > 0 else {
                return NSRect(origin: .zero, size: cell)
            }
            if location < view.string.utf16.count {
                let glyph = layout.glyphIndexForCharacter(at: location)
                let bounds = layout.boundingRect(forGlyphRange: NSRange(location: glyph, length: 1), in: container)
                return NSRect(x: bounds.minX, y: bounds.minY, width: cell.width, height: bounds.height)
            }
            let last = layout.numberOfGlyphs - 1
            let line = layout.lineFragmentRect(forGlyphAt: last, effectiveRange: nil)
            let bounds = layout.boundingRect(forGlyphRange: NSRange(location: last, length: 1), in: container)
            return NSRect(x: bounds.maxX, y: line.minY, width: cell.width, height: line.height)
        }
    }
#endif
