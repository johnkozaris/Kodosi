import QuartzCore
#if os(macOS)
    import AppKit
#else
    import UIKit
#endif

final class LiveLine: CALayer {
    struct Drawn: Equatable {
        let paragraph: Int
        let range: NSRange
        let place: CGRect

        init(_ fragment: NSTextLayoutFragment, line: NSTextLineFragment, paragraph: Int) {
            let frame = fragment.layoutFragmentFrame
            self.paragraph = paragraph
            range = line.characterRange
            place = line.typographicBounds.offsetBy(dx: frame.minX, dy: frame.minY)
        }
    }

    private static let overhang = CGSize(width: 8, height: 4)

    let line: NSTextLineFragment
    let drawn: Drawn
    var layoutWidth: CGFloat
    var layoutBottom: CGFloat
    private let origin: CGPoint

    var paragraph: Int {
        drawn.paragraph
    }

    init(_ line: NSTextLineFragment, drawn: Drawn, width: CGFloat, bottom: CGFloat, scale: CGFloat, raised: CGFloat) {
        self.line = line
        self.drawn = drawn
        layoutWidth = width
        layoutBottom = bottom
        let left = drawn.place.minX.rounded(.down)
        let top = (drawn.place.minY * scale - 0.001).rounded(.up) / scale - raised
        origin = CGPoint(x: drawn.place.minX - left + Self.overhang.width, y: Self.overhang.height)
        super.init()
        contentsScale = scale
        anchorPoint = .zero
        bounds = CGRect(
            x: 0, y: 0, width: (drawn.place.width + 2 * Self.overhang.width).rounded(.up),
            height: (drawn.place.height + 2 * Self.overhang.height).rounded(.up),
        )
        position = CGPoint(x: left - Self.overhang.width, y: top - Self.overhang.height)
        setNeedsDisplay()
    }

    override init(layer: Any) {
        guard let other = layer as? LiveLine else { fatalError("A line layer copies only a line layer") }
        line = other.line
        drawn = other.drawn
        layoutWidth = other.layoutWidth
        layoutBottom = other.layoutBottom
        origin = other.origin
        super.init(layer: layer)
    }

    @available(*, unavailable)
    required init?(coder _: NSCoder) {
        fatalError("init(coder:) is not available")
    }

    override func draw(in context: CGContext) {
        line.draw(at: origin, in: context)
    }

    override func action(forKey _: String) -> any CAAction? {
        nil
    }
}
