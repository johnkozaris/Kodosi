import KodosiBridge
import QuartzCore
import SwiftUI
#if os(macOS)
    import AppKit

    typealias LivePlatformView = NSView
#else
    import UIKit

    typealias LivePlatformView = UIView
#endif

enum LivePart: Hashable {
    case block(Int)
    case lines
}

struct LiveText: View {
    @Environment(\.theme) private var theme
    #if os(iOS)
        @Environment(\.dynamicTypeSize) private var typeSize
    #endif
    let reading: LiveReading
    let part: LivePart
    let look: LiveLook
    var caret = false

    var body: some View {
        #if os(iOS)
            let font = look.font(theme, size: typeSize)
        #else
            let font = look.font(theme)
        #endif
        let baseline = LivePen.baseline(of: font)
        LivePage(reading: reading, part: part, look: look, font: font, caret: caret)
            .allowsHitTesting(false)
            .alignmentGuide(.firstTextBaseline) { _ in baseline }
    }
}

private struct LivePage {
    let reading: LiveReading
    let part: LivePart
    let look: LiveLook
    let font: KodosiFont.Native
    let caret: Bool

    @MainActor
    func show(in view: LiveTextView, _ environment: EnvironmentValues) {
        let theme = environment.theme
        let key = LiveTextView.Key(
            look: look, font: font, dark: theme.isDark, caret: caret ? (theme.motion.loops ? .typing : .steady) : nil,
        )
        view.set(reading, part: part, key: key) {
            (
                LivePen(look, font: font, theme: theme, environment: environment),
                Cursor(color: theme.colors.accent, radius: 1, blink: key.caret ?? .steady),
                environment,
            )
        }
    }
}

#if os(macOS)
    extension LivePage: NSViewRepresentable {
        func makeNSView(context _: Context) -> LiveTextView {
            LiveTextView()
        }

        func updateNSView(_ view: LiveTextView, context: Context) {
            show(in: view, context.environment)
        }

        func sizeThatFits(_ proposal: ProposedViewSize, nsView: LiveTextView, context _: Context) -> CGSize? {
            nsView.fit(proposal.width)
        }

        static func dismantleNSView(_ view: LiveTextView, coordinator _: ()) {
            view.leave()
        }
    }
#else
    extension LivePage: UIViewRepresentable {
        func makeUIView(context _: Context) -> LiveTextView {
            LiveTextView()
        }

        func updateUIView(_ view: LiveTextView, context: Context) {
            show(in: view, context.environment)
        }

        func sizeThatFits(_ proposal: ProposedViewSize, uiView: LiveTextView, context _: Context) -> CGSize? {
            uiView.fit(proposal.width)
        }

        static func dismantleUIView(_ view: LiveTextView, coordinator _: ()) {
            view.leave()
        }
    }
#endif

final class LiveTextView: LivePlatformView {
    struct Key: Equatable {
        let look: LiveLook
        let font: KodosiFont.Native
        let dark: Bool
        let caret: CursorBlock.Blink?
    }

    private static let caretSize = CGSize(width: 6, height: 14)

    private let words = NSTextContentStorage()
    private let layout = NSTextLayoutManager()
    private let room = NSTextContainer(size: .zero)
    private var lines: [LiveLine] = []
    private var caret: CALayer?
    private weak var reading: LiveReading?
    private var part = LivePart.lines
    private var key: Key?
    private var pen: LivePen?
    private var caretSpec: (cursor: Cursor, environment: EnvironmentValues)?
    private var used = CGSize.zero

    override init(frame: CGRect) {
        super.init(frame: frame)
        room.lineFragmentPadding = 0
        layout.textContainer = room
        words.addTextLayoutManager(layout)
        #if os(macOS)
            wantsLayer = true
            setAccessibilityElement(true)
            setAccessibilityRole(.staticText)
        #else
            isUserInteractionEnabled = false
            backgroundColor = .clear
            isAccessibilityElement = true
            accessibilityTraits = [.staticText, .updatesFrequently]
            registerForTraitChanges([UITraitDisplayScale.self]) { (view: LiveTextView, _: UITraitCollection) in
                view.rescale()
            }
        #endif
    }

    @available(*, unavailable)
    required init?(coder _: NSCoder) {
        fatalError("init(coder:) is not available")
    }

    #if os(macOS)
        override var isFlipped: Bool {
            true
        }

        override func hitTest(_: NSPoint) -> NSView? {
            nil
        }

        override func accessibilityValue() -> Any? {
            words.textStorage?.string
        }

        override func viewDidChangeBackingProperties() {
            super.viewDidChangeBackingProperties()
            rescale()
        }

        private var scale: CGFloat {
            window?.backingScaleFactor ?? NSScreen.main?.backingScaleFactor ?? 2
        }
    #else
        override var accessibilityLabel: String? {
            get { words.textStorage?.string }
            set {}
        }

        private var scale: CGFloat {
            let value = traitCollection.displayScale
            if value > 0 {
                return value
            }
            return max(window?.screen.scale ?? 2, 1)
        }
    #endif

    private var host: CALayer? {
        layer
    }

    func set(
        _ reading: LiveReading, part: LivePart, key: Key, with make: () -> (LivePen, Cursor, EnvironmentValues),
    ) {
        let moved = self.reading !== reading || self.part != part
        if self.reading !== reading {
            self.reading?.remove(self)
            reading.add(self)
            self.reading = reading
        }
        self.part = part
        guard moved || key != self.key else { return }
        let (pen, cursor, environment) = make()
        self.key = key
        self.pen = pen
        caretSpec = key.caret != nil ? (cursor, environment) : nil
        drawCaret()
        inked(laying: false)
        lay(from: 0, tells: true)
    }

    private func drawCaret() {
        caret?.removeFromSuperlayer()
        caret = nil
        guard let caretSpec else { return }
        let caret = CALayer()
        caret.actions = ["position": NSNull(), "bounds": NSNull()]
        Cursor.draw(caretSpec.cursor, LayerCanvas(layer: caret, size: Self.caretSize, scale: scale, environment: caretSpec.environment))
        host?.addSublayer(caret)
        self.caret = caret
    }

    func leave() {
        reading?.remove(self)
        reading = nil
    }

    func inked() {
        inked(laying: true)
    }

    private func inked(laying: Bool) {
        guard let reading, let pen else { return }
        switch part {
        case let .block(row):
            switch reading.block(at: row)?.body {
            case let .text(runs), let .heading(_, runs): show(pen.text(runs), laying: laying)
            case let .code(_, code): show(pen.code(code), laying: laying)
            case .table, .rule, nil: break
            }
        case .lines:
            show(pen.lines(reading.blocks), laying: laying)
        }
    }

    func fit(_ width: CGFloat?) -> CGSize {
        guard key?.look != .code else { return used }
        guard let width, width.isFinite, width >= 1 else {
            return CGSize(width: width == 0 ? 0 : max(room.size.width, used.width), height: used.height)
        }
        if room.size.width != width {
            room.size = CGSize(width: width, height: 0)
            lay(from: 0, tells: false)
        }
        return CGSize(width: width, height: used.height)
    }

    private func show(_ text: NSAttributedString, laying: Bool) {
        guard let store = words.textStorage else { return }
        let kept = store.sharedStart(with: text)
        guard kept < store.length || kept < text.length else { return }
        words.performEditingTransaction {
            store.replaceCharacters(
                in: NSRange(location: kept, length: store.length - kept),
                with: text.attributedSubstring(from: NSRange(location: kept, length: text.length - kept)),
            )
        }
        if laying {
            lay(from: kept, tells: true)
        }
    }

    private func lay(from changed: Int, tells: Bool) {
        guard let store = words.textStorage, let host else { return }
        let location = store.length > 0 && changed >= store.length ? store.length - 1 : min(changed, store.length)
        let start = (store.string as NSString)
            .paragraphRange(for: NSRange(location: location, length: 0)).location
        var before: [LiveLine] = []
        while let last = lines.last, last.paragraph >= start {
            lines.removeLast()
            if last.paragraph == start {
                before.append(last)
            } else {
                last.removeFromSuperlayer()
            }
        }
        before.reverse()
        var kept = [Bool](repeating: false, count: before.count)
        let scale = scale
        let raised = pen.map { Self.raised($0.font, scale: scale) } ?? 0
        var end: (fragment: NSTextLayoutFragment, line: NSTextLineFragment)?
        let from = words.location(words.documentRange.location, offsetBy: start) ?? words.documentRange.location
        layout.enumerateTextLayoutFragments(from: from, options: [.ensuresLayout]) { fragment in
            let paragraph = self.words.offset(from: self.words.documentRange.location, to: fragment.rangeInElement.location)
            let frame = fragment.layoutFragmentFrame
            for (index, line) in fragment.textLineFragments.enumerated() {
                let drawn = LiveLine.Drawn(fragment, line: line, paragraph: paragraph)
                if paragraph == start, index < before.count, before[index].drawn == drawn,
                   before[index].contentsScale == scale, NSMaxRange(drawn.range) <= changed - start
                {
                    before[index].layoutWidth = frame.width
                    before[index].layoutBottom = frame.maxY
                    self.lines.append(before[index])
                    kept[index] = true
                } else {
                    let layer = LiveLine(line, drawn: drawn, width: frame.width, bottom: frame.maxY, scale: scale, raised: raised)
                    host.insertSublayer(layer, at: UInt32(self.lines.count))
                    self.lines.append(layer)
                }
                end = (fragment, line)
            }
            return true
        }
        for (index, line) in before.enumerated() where !kept[index] {
            line.removeFromSuperlayer()
        }
        let size = CGSize(
            width: (lines.map(\.layoutWidth).max() ?? 0).rounded(.up),
            height: lines.last.map { (($0.layoutBottom + (pen?.lift ?? 0)) * scale - 0.001).rounded(.up) / scale } ?? 0,
        )
        placeCaret(after: end, fallback: lines.last, scale: scale)
        let wraps = key?.look != .code
        guard wraps ? size.height != used.height : size != used else {
            used = size
            return
        }
        used = size
        if tells {
            invalidateIntrinsicContentSize()
        }
    }

    private static func raised(_ font: KodosiFont.Native, scale: CGFloat) -> CGFloat {
        #if os(macOS)
            0
        #else
            (font.ascender * scale).truncatingRemainder(dividingBy: 1) < 0.5 ? 1 / scale : 0
        #endif
    }

    private func placeCaret(
        after end: (fragment: NSTextLayoutFragment, line: NSTextLineFragment)?,
        fallback: LiveLine?,
        scale: CGFloat,
    ) {
        guard let caret, let key else { return }
        var place = CGPoint(x: 0, y: LivePen.baseline(of: key.font) - Self.caretSize.height)
        if let (fragment, line) = end {
            let last = line.locationForCharacter(at: line.characterRange.upperBound)
            let bounds = line.typographicBounds
            place = CGPoint(
                x: fragment.layoutFragmentFrame.minX + bounds.minX + last.x + 3,
                y: fragment.layoutFragmentFrame.minY + bounds.minY + line.glyphOrigin.y - Self.caretSize.height,
            )
        } else if let fallback {
            let last = fallback.line.locationForCharacter(at: fallback.line.characterRange.upperBound)
            place = CGPoint(
                x: fallback.drawn.place.minX + last.x + 3,
                y: fallback.drawn.place.minY + fallback.line.glyphOrigin.y - Self.caretSize.height,
            )
        }
        place = CGPoint(x: (place.x * scale).rounded() / scale, y: (place.y * scale).rounded() / scale)
        caret.frame = CGRect(origin: place, size: Self.caretSize)
    }

    private func rescale() {
        drawCaret()
        lay(from: 0, tells: true)
    }
}
