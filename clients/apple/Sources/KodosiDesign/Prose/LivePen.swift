import KodosiBridge
import SwiftUI
#if os(macOS)
    import AppKit

    typealias LiveTone = NSColor
#else
    import UIKit

    typealias LiveTone = UIColor
#endif

enum LiveLook: Hashable {
    case body(quoted: Bool)
    case heading(Int)
    case code
    case thought
}

extension LiveLook {
    #if os(macOS)
        @MainActor
        func font(_ theme: AppTheme) -> NSFont {
            LivePen.font(LivePen.Face(look: self, font: theme.appFont, size: theme.textScale)) {
                switch self {
                case .body: KodosiFont.native(theme.appFont, size: theme.scaled(13), weight: .regular)
                case let .heading(level):
                    KodosiFont.native(theme.appFont, size: theme.scaled(level == 1 ? 17 : level == 2 ? 15 : 13), weight: .semibold)
                case .code: .monospacedSystemFont(ofSize: theme.scaled(11), weight: .regular)
                case .thought: KodosiFont.native(theme.appFont, size: theme.scaled(12), weight: .regular)
                }
            }
        }
    #else
        @MainActor
        func font(_ theme: AppTheme, size: DynamicTypeSize) -> UIFont {
            LivePen.font(LivePen.Face(look: self, font: theme.appFont, size: size)) {
                let (style, weight): (UIFont.TextStyle, UIFont.Weight) = switch self {
                case .body: (.body, .regular)
                case let .heading(level): (level == 1 ? .title2 : level == 2 ? .title3 : .headline, .semibold)
                case .code: (.caption1, .regular)
                case .thought: (.footnote, .regular)
                }
                let traits = UITraitCollection(preferredContentSizeCategory: UIContentSizeCategory(size))
                let sized = UIFont.preferredFont(forTextStyle: style, compatibleWith: traits)
                if self == .code {
                    return .monospacedSystemFont(ofSize: sized.pointSize, weight: weight)
                }
                if theme.appFont == .kodosi {
                    let large = UITraitCollection(preferredContentSizeCategory: .large)
                    let points = UIFont.preferredFont(forTextStyle: style, compatibleWith: large).pointSize
                    return UIFontMetrics(forTextStyle: style)
                        .scaledFont(for: KodosiFont.native(.kodosi, size: points, weight: weight), compatibleWith: traits)
                }
                return .systemFont(ofSize: sized.pointSize, weight: weight)
            }
        }

        @MainActor
        func leading(_ theme: AppTheme, size: DynamicTypeSize) -> CGFloat {
            guard case let .heading(level) = self, theme.appFont != .kodosi else { return 0 }
            let traits = UITraitCollection(preferredContentSizeCategory: UIContentSizeCategory(size))
            return UIFont.preferredFont(forTextStyle: level == 1 ? .title2 : level == 2 ? .title3 : .headline, compatibleWith: traits)
                .leading
        }
    #endif

    func tracking(_ theme: AppTheme) -> CGFloat {
        switch self {
        case .body: theme.appFont == .kodosi ? 0 : -0.08 * theme.textScale
        case .heading(1): -0.3
        case .heading(2): -0.2
        case .heading, .code, .thought: 0
        }
    }

    var lineSpacing: CGFloat {
        switch self {
        case .body: 3
        case .heading: 0
        case .code, .thought: 2
        }
    }
}

@MainActor
struct LivePen {
    struct Face: Hashable {
        let look: LiveLook
        let font: AppFont
        #if os(macOS)
            let size: CGFloat
        #else
            let size: DynamicTypeSize
        #endif
    }

    private static var fonts: [Face: KodosiFont.Native] = [:]
    private static var baselines: [KodosiFont.Native: CGFloat] = [:]

    static func font(_ face: Face, make: () -> KodosiFont.Native) -> KodosiFont.Native {
        if let font = fonts[face] {
            return font
        }
        let font = make()
        fonts[face] = font
        return font
    }

    let look: LiveLook
    let lift: CGFloat
    let font: KodosiFont.Native
    private let faces: [KodosiFont.Native]
    private let color: LiveTone
    private let codeGround: LiveTone
    private let link: LiveTone
    private let tracking: CGFloat
    private let paragraph: NSParagraphStyle

    init(_ look: LiveLook, font: KodosiFont.Native, theme: AppTheme, environment: EnvironmentValues) {
        #if os(macOS)
            let leading: CGFloat = 0
        #else
            let leading = look.leading(theme, size: environment.dynamicTypeSize)
        #endif
        func tone(_ color: Color) -> LiveTone {
            #if os(macOS)
                NSColor(cgColor: color.resolve(in: environment).cgColor) ?? .clear
            #else
                UIColor(cgColor: color.resolve(in: environment).cgColor)
            #endif
        }
        self.init(look, font: font, theme: theme, leading: leading, tone: tone)
    }

    init(_ look: LiveLook, font: KodosiFont.Native, theme: AppTheme, leading: CGFloat = 0, tone: (Color) -> LiveTone) {
        self.look = look
        self.font = font
        let weight: KodosiFont.Native.Weight = if case .heading = look { .semibold } else { .regular }
        let mono = KodosiFont.Native.monospacedSystemFont(ofSize: font.pointSize, weight: weight)
        faces = (0 ..< 8).map { Self.face($0 & 4 != 0 ? mono : font, strong: $0 & 1 != 0, emphasis: $0 & 2 != 0) }
        color = switch look {
        case .body(quoted: true), .thought: tone(theme.colors.inkMuted)
        case .body, .heading, .code: tone(theme.colors.ink)
        }
        codeGround = tone(theme.colors.ink.opacity(0.08))
        link = tone(theme.colors.accentStrong)
        tracking = look.tracking(theme)
        lift = Self.lift(of: font)
        let paragraph = NSMutableParagraphStyle()
        paragraph.lineSpacing = look.lineSpacing + lift + leading
        self.paragraph = paragraph
    }

    private static func lift(of font: KodosiFont.Native) -> CGFloat {
        #if os(macOS)
            let ascent = font.ascender
            let descent = -font.descender
            let line = ascent + descent + font.leading
            return max(0, ascent.rounded(.up) + descent.rounded(.up) + font.leading.rounded(.up) - line.rounded(.up))
        #else
            return 0
        #endif
    }

    static func baseline(of font: KodosiFont.Native) -> CGFloat {
        if let baseline = baselines[font] {
            return baseline
        }
        let words = NSTextContentStorage()
        let layout = NSTextLayoutManager()
        let room = NSTextContainer(size: .zero)
        room.lineFragmentPadding = 0
        layout.textContainer = room
        words.addTextLayoutManager(layout)
        words.textStorage?.setAttributedString(NSAttributedString(string: "A", attributes: [.font: font]))
        var baseline = font.ascender
        layout.enumerateTextLayoutFragments(from: layout.documentRange.location, options: [.ensuresLayout]) { fragment in
            if let line = fragment.textLineFragments.first {
                baseline = fragment.layoutFragmentFrame.minY + line.typographicBounds.minY + line.glyphOrigin.y
            }
            return false
        }
        baselines[font] = baseline
        return baseline
    }

    func text(_ runs: [ProseRun], interactive: Bool = false) -> NSAttributedString {
        let text = NSMutableAttributedString()
        for run in runs {
            let target = run.target
            var ink = attributes(
                strong: run.strong, emphasis: run.emphasis, code: run.code, ground: run.code, struck: run.struck, linked: target != nil,
            )
            if interactive { ink[.link] = target }
            text.append(NSAttributedString(string: run.text, attributes: ink))
        }
        return text
    }

    func code(_ code: String) -> NSAttributedString {
        NSAttributedString(string: code, attributes: attributes())
    }

    func lines(_ blocks: [ProseBlock]) -> NSAttributedString {
        let lines = NSMutableAttributedString()
        for block in blocks {
            let line: NSAttributedString
            switch block.body {
            case let .text(runs), let .heading(_, runs): line = text(runs)
            case let .code(_, code): line = NSAttributedString(string: code, attributes: attributes(code: true))
            case let .table(table): line = NSAttributedString(string: table.plain, attributes: attributes())
            case .rule: continue
            }
            guard line.length > 0 else { continue }
            lines.append(NSAttributedString(string: (lines.length > 0 ? "\n" : "") + (block.mark?.plain ?? ""), attributes: attributes()))
            lines.append(line)
        }
        return lines
    }

    private func attributes(
        strong: Bool = false, emphasis: Bool = false, code: Bool = false, ground: Bool = false, struck: Bool = false,
        linked: Bool = false,
    ) -> [NSAttributedString.Key: Any] {
        var attributes: [NSAttributedString.Key: Any] = [
            .font: faces[(strong ? 1 : 0) | (emphasis ? 2 : 0) | (code ? 4 : 0)],
            .foregroundColor: linked ? link : color,
            .paragraphStyle: paragraph,
        ]
        if tracking != 0 {
            attributes[.tracking] = tracking
        }
        if ground {
            attributes[.backgroundColor] = codeGround
        }
        if struck {
            attributes[.strikethroughStyle] = NSUnderlineStyle.single.rawValue
        }
        return attributes
    }

    private static func face(_ font: KodosiFont.Native, strong: Bool, emphasis: Bool) -> KodosiFont.Native {
        guard strong || emphasis else { return font }
        let descriptor = font.fontDescriptor
        var traits = descriptor.symbolicTraits
        #if os(macOS)
            if strong {
                traits.insert(.bold)
            }
            if emphasis {
                traits.insert(.italic)
            }
            return NSFont(descriptor: descriptor.withSymbolicTraits(traits), size: font.pointSize) ?? font
        #else
            if strong {
                traits.insert(.traitBold)
            }
            if emphasis {
                traits.insert(.traitItalic)
            }
            return UIFont(descriptor: descriptor.withSymbolicTraits(traits) ?? descriptor, size: font.pointSize)
        #endif
    }
}

extension NSAttributedString {
    func sharedStart(with other: NSAttributedString) -> Int {
        let most = min(length, other.length)
        guard most > 0 else { return 0 }
        var same = (string as NSString).commonPrefix(with: other.string, options: .literal).utf16.count
        same = min(same, most)
        var at = 0
        while at < same {
            var mine = NSRange()
            var theirs = NSRange()
            let looks = attributes(at: at, effectiveRange: &mine)
            let otherLooks = other.attributes(at: at, effectiveRange: &theirs)
            guard NSDictionary(dictionary: looks).isEqual(to: otherLooks) else { return at }
            at = min(NSMaxRange(mine), NSMaxRange(theirs))
        }
        guard same < most else { return same }
        return (string as NSString).rangeOfComposedCharacterSequence(at: same).location
    }
}
