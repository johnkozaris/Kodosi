import CoreGraphics
import CoreImage
import Foundation
import ImageIO
import KodosiBridge
import SwiftUI
import UniformTypeIdentifiers

public struct CanvasMarkupStroke: Equatable, Sendable {
    public let points: [CGPoint] // Normalized 0...1 relative to frozen image dimensions
    public let color: CanvasMarkupColor
    public let widthFraction: CGFloat
    public let alpha: CGFloat

    public init(points: [CGPoint], color: CanvasMarkupColor, widthFraction: CGFloat, alpha: CGFloat = 1) {
        self.points = points
        self.color = color
        self.widthFraction = widthFraction
        self.alpha = alpha
    }
}

public enum CanvasMarkupColor: String, CaseIterable, Sendable {
    case red
    case blue
    case ink
    case highlight

    var rgba: (r: CGFloat, g: CGFloat, b: CGFloat, a: CGFloat) {
        switch self {
        case .red: (0.88, 0.24, 0.24, 1)
        case .blue: (0.15, 0.39, 0.92, 1)
        case .ink: (0.09, 0.09, 0.11, 1)
        case .highlight: (0.98, 0.80, 0.08, 0.42)
        }
    }

    var swiftUIColor: Color {
        let c = rgba
        return Color(red: c.r, green: c.g, blue: c.b, opacity: c.a)
    }

    var swatchColor: Color {
        let c = rgba
        return Color(red: c.r, green: c.g, blue: c.b)
    }

    var widthFraction: CGFloat {
        self == .highlight ? 0.028 : 0.0065
    }
}

public enum CanvasMarkupRenderer {
    private static let ciContext = CIContext(options: [.useSoftwareRenderer: false])

    public static func image(from still: VideoStill) -> CGImage? {
        still.buffer.withUnsafeBuffer { buffer in
            var ci = CIImage(cvPixelBuffer: buffer)
            if let region = still.region, region.width > 0, region.height > 0 {
                let extent = ci.extent
                let flipped = CGRect(
                    x: region.origin.x,
                    y: extent.height - region.maxY,
                    width: region.width,
                    height: region.height,
                ).intersection(extent)
                if !flipped.isEmpty {
                    ci = ci.cropped(to: flipped)
                }
            }
            return ciContext.createCGImage(ci, from: ci.extent)
        }
    }

    /// Renders frozen snapshot + normalized freehand strokes into a crisp PNG.
    public static func composite(base: CGImage, strokes: [CanvasMarkupStroke]) -> Data? {
        let width = base.width
        let height = base.height
        guard width > 0, height > 0 else { return nil }
        let colorSpace = CGColorSpaceCreateDeviceRGB()
        guard let ctx = CGContext(
            data: nil,
            width: width,
            height: height,
            bitsPerComponent: 8,
            bytesPerRow: 0,
            space: colorSpace,
            bitmapInfo: CGImageAlphaInfo.premultipliedLast.rawValue,
        ) else { return nil }

        let full = CGRect(x: 0, y: 0, width: width, height: height)
        ctx.draw(base, in: full)
        ctx.setLineCap(.round)
        ctx.setLineJoin(.round)

        let diag = hypot(CGFloat(width), CGFloat(height))
        for stroke in strokes where !stroke.points.isEmpty {
            let rgba = stroke.color.rgba
            ctx.setStrokeColor(red: rgba.r, green: rgba.g, blue: rgba.b, alpha: rgba.a * stroke.alpha)
            ctx.setLineWidth(max(2, diag * stroke.widthFraction))
            // CoreGraphics origin is bottom-left; normalized points use top-left origin.
            let mapped = stroke.points.map {
                CGPoint(x: $0.x * CGFloat(width), y: (1 - $0.y) * CGFloat(height))
            }
            ctx.beginPath()
            if mapped.count == 1, let p = mapped.first {
                ctx.move(to: p)
                ctx.addLine(to: CGPoint(x: p.x + 0.5, y: p.y + 0.5))
            } else if let first = mapped.first {
                ctx.move(to: first)
                for index in 1 ..< mapped.count {
                    let prev = mapped[index - 1]
                    let curr = mapped[index]
                    let mid = CGPoint(x: (prev.x + curr.x) / 2, y: (prev.y + curr.y) / 2)
                    ctx.addQuadCurve(to: mid, control: prev)
                }
                if let last = mapped.last {
                    ctx.addLine(to: last)
                }
            }
            ctx.strokePath()
        }

        guard let out = ctx.makeImage() else { return nil }
        let png = NSMutableData()
        guard let dest = CGImageDestinationCreateWithData(png, UTType.png.identifier as CFString, 1, nil) else {
            return nil
        }
        CGImageDestinationAddImage(dest, out, nil)
        guard CGImageDestinationFinalize(dest) else { return nil }
        return png as Data
    }
}

/// Full-panel inert markup surface rendered over a frozen snapshot so pen strokes
/// can never activate the live Canvas UI underneath.
public struct CanvasMarkupView: View {
    @Environment(\.theme) private var theme
    let frozen: CGImage
    let title: String
    let sending: Bool
    let onCancel: () -> Void
    let onSend: (Data, String) -> Void

    @State private var strokes: [CanvasMarkupStroke] = []
    @State private var activePoints: [CGPoint] = []
    @State private var color: CanvasMarkupColor = .red
    @State private var note = ""

    public init(
        frozen: CGImage,
        title: String,
        sending: Bool,
        onCancel: @escaping () -> Void,
        onSend: @escaping (Data, String) -> Void,
    ) {
        self.frozen = frozen
        self.title = title
        self.sending = sending
        self.onCancel = onCancel
        self.onSend = onSend
    }

    public var body: some View {
        VStack(spacing: 0) {
            topBar
            Rectangle().fill(theme.colors.hairline.opacity(0.6)).frame(height: 0.5)
            frozenCanvas
                .frame(maxWidth: .infinity, maxHeight: .infinity)
            Rectangle().fill(theme.colors.hairline.opacity(0.6)).frame(height: 0.5)
            bottomBar
        }
        .background(theme.colors.sheet)
        .contentShape(Rectangle())
        .accessibilityElement(children: .contain)
        .accessibilityIdentifier("canvas.markup")
    }

    private var topBar: some View {
        HStack(spacing: 10) {
            Button(action: onCancel) {
                Text("Cancel", bundle: .module)
            }
            .buttonStyle(.kodosi(.ghost, size: .small))
            .disabled(sending)

            Text(title)
                .appTextStyle(.footnote)
                .fontWeight(.semibold)
                .foregroundStyle(theme.colors.inkMuted)
                .lineLimit(1)
                .truncationMode(.middle)
                .frame(maxWidth: .infinity, alignment: .leading)

            HStack(spacing: 6) {
                ForEach(CanvasMarkupColor.allCases, id: \.self) { choice in
                    Button {
                        color = choice
                    } label: {
                        Circle()
                            .fill(choice.swatchColor)
                            .frame(width: 18, height: 18)
                            .overlay {
                                if color == choice {
                                    Circle()
                                        .strokeBorder(theme.colors.ink, lineWidth: 2)
                                        .padding(-3)
                                }
                            }
                            .padding(4)
                    }
                    .buttonStyle(.plain)
                    .accessibilityLabel(colorLabel(choice))
                }
            }

            IconButton(title: "Undo", bundle: .module, symbol: .undo, identifier: "canvas.markup.undo", size: 28) {
                if !strokes.isEmpty { strokes.removeLast() }
            }
            .disabled(strokes.isEmpty || sending)

            IconButton(title: "Clear", bundle: .module, symbol: .trash, identifier: "canvas.markup.clear", size: 28) {
                strokes.removeAll()
                activePoints.removeAll()
            }
            .disabled(strokes.isEmpty || sending)
        }
        .padding(.horizontal, 12)
        .padding(.vertical, 8)
    }

    private var frozenCanvas: some View {
        GeometryReader { geo in
            let imageRect = Self.aspectFitRect(
                imageSize: CGSize(width: frozen.width, height: frozen.height),
                in: geo.size,
            )
            ZStack(alignment: .topLeading) {
                theme.colors.well.opacity(0.6)
                Image(decorative: frozen, scale: 1)
                    .resizable()
                    .frame(width: imageRect.width, height: imageRect.height)
                    .position(x: imageRect.midX, y: imageRect.midY)
                    .allowsHitTesting(false)

                Canvas { context, _ in
                    let diag = hypot(imageRect.width, imageRect.height)
                    for stroke in strokes {
                        draw(stroke, in: imageRect, diag: diag, context: &context)
                    }
                    if !activePoints.isEmpty {
                        let current = CanvasMarkupStroke(
                            points: activePoints,
                            color: color,
                            widthFraction: color.widthFraction,
                        )
                        draw(current, in: imageRect, diag: diag, context: &context)
                    }
                }
                .allowsHitTesting(false)
            }
            .contentShape(Rectangle())
            .gesture(
                DragGesture(minimumDistance: 0, coordinateSpace: .local)
                    .onChanged { value in
                        guard !sending, imageRect.width > 0, imageRect.height > 0 else { return }
                        let nx = min(max((value.location.x - imageRect.minX) / imageRect.width, 0), 1)
                        let ny = min(max((value.location.y - imageRect.minY) / imageRect.height, 0), 1)
                        activePoints.append(CGPoint(x: nx, y: ny))
                    }
                    .onEnded { _ in
                        guard !activePoints.isEmpty else { return }
                        strokes.append(CanvasMarkupStroke(
                            points: activePoints,
                            color: color,
                            widthFraction: color.widthFraction,
                        ))
                        activePoints.removeAll()
                    },
            )
        }
    }

    private var bottomBar: some View {
        HStack(spacing: 10) {
            TextField(
                String(localized: "Add a note about your markup…", bundle: .module),
                text: $note,
            )
            .textFieldStyle(.plain)
            .appTextStyle(.body)
            .padding(.horizontal, 12)
            .padding(.vertical, 8)
            .background(theme.colors.well, in: RoundedRectangle(cornerRadius: Radius.md, style: .continuous))
            .disabled(sending)
            .onSubmit(sendMarkup)

            Button(action: sendMarkup) {
                HStack(spacing: 6) {
                    if sending {
                        Spinner(size: 12)
                    } else {
                        Image(icon: .send).font(.system(size: 12, weight: .semibold))
                    }
                    Text("Send to chat", bundle: .module)
                }
            }
            .buttonStyle(.kodosi(.primary, size: .small))
            .disabled(sending || (strokes.isEmpty && note.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty))
            .accessibilityIdentifier("canvas.markup.send")
        }
        .padding(.horizontal, 12)
        .padding(.vertical, 8)
    }

    private func sendMarkup() {
        guard !sending, let png = CanvasMarkupRenderer.composite(base: frozen, strokes: strokes) else { return }
        onSend(png, note.trimmingCharacters(in: .whitespacesAndNewlines))
    }

    private func draw(_ stroke: CanvasMarkupStroke, in rect: CGRect, diag: CGFloat, context: inout GraphicsContext) {
        guard !stroke.points.isEmpty else { return }
        var path = Path()
        let mapped = stroke.points.map {
            CGPoint(x: rect.minX + $0.x * rect.width, y: rect.minY + $0.y * rect.height)
        }
        if mapped.count == 1, let p = mapped.first {
            path.move(to: p)
            path.addLine(to: CGPoint(x: p.x + 0.5, y: p.y + 0.5))
        } else if let first = mapped.first {
            path.move(to: first)
            for idx in 1 ..< mapped.count {
                let prev = mapped[idx - 1]
                let curr = mapped[idx]
                let mid = CGPoint(x: (prev.x + curr.x) / 2, y: (prev.y + curr.y) / 2)
                path.addQuadCurve(to: mid, control: prev)
            }
            if let last = mapped.last {
                path.addLine(to: last)
            }
        }
        context.stroke(
            path,
            with: .color(stroke.color.swiftUIColor),
            style: StrokeStyle(lineWidth: max(2, diag * stroke.widthFraction), lineCap: .round, lineJoin: .round),
        )
    }

    private func colorLabel(_ choice: CanvasMarkupColor) -> String {
        switch choice {
        case .red: String(localized: "Red", bundle: .module)
        case .blue: String(localized: "Blue", bundle: .module)
        case .ink: String(localized: "Ink", bundle: .module)
        case .highlight: String(localized: "Highlight", bundle: .module)
        }
    }

    private static func aspectFitRect(imageSize: CGSize, in container: CGSize) -> CGRect {
        guard imageSize.width > 0, imageSize.height > 0, container.width > 0, container.height > 0 else {
            return CGRect(origin: .zero, size: container)
        }
        let scale = min(container.width / imageSize.width, container.height / imageSize.height)
        let w = imageSize.width * scale
        let h = imageSize.height * scale
        return CGRect(x: (container.width - w) / 2, y: (container.height - h) / 2, width: w, height: h)
    }
}
