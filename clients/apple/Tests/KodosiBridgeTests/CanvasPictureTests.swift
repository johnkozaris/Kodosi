#if os(macOS)
    import CoreGraphics
    import Foundation
    import ImageIO
    @testable import KodosiDesign
    import Testing
    import UniformTypeIdentifiers

    private func makePNG(width: Int, height: Int) throws -> Data {
        let colorSpace = CGColorSpaceCreateDeviceRGB()
        let bitmapInfo = CGBitmapInfo.byteOrder32Big.rawValue | CGImageAlphaInfo.premultipliedLast.rawValue
        let context = try #require(CGContext(data: nil, width: width, height: height, bitsPerComponent: 8,
                                             bytesPerRow: width * 4, space: colorSpace, bitmapInfo: bitmapInfo))
        context.setFillColor(red: 0.16, green: 0.7, blue: 0.86, alpha: 1)
        context.fill(CGRect(x: 0, y: 0, width: width, height: height))
        let image = try #require(context.makeImage())
        let out = NSMutableData()
        let dest = try #require(CGImageDestinationCreateWithData(out, UTType.png.identifier as CFString, 1, nil))
        CGImageDestinationAddImage(dest, image, nil)
        #expect(CGImageDestinationFinalize(dest))
        return out as Data
    }

    @Test func `a bounded canvas picture still copies the original full resolution PNG`() async throws {
        let png = try makePNG(width: 5000, height: 100)
        let decoded = try #require(await CanvasPicture.decoder.decode(png))
        #expect(decoded.width == CanvasPicture.maxPixelSide && decoded.height < 100)
        let copied = await CanvasPicture.pasteboardItems(data: png, image: decoded)
        #expect(copied.contains { $0.type == UTType.png.identifier && $0.data == png })
    }

    @Test func `canvas detects valid ink svg and svg pictures while rejecting non svg bytes`() {
        let valid = Data("<svg xmlns=\"http://www.w3.org/2000/svg\" viewBox=\"0 0 100 100\"><path d=\"M0 0L10 10\"/></svg>".utf8)
        #expect(CanvasSvg.isSvg(name: "Solutions.ink.svg", data: valid))
        #expect(CanvasSvg.isSvg(name: "diagram.SVG", data: valid))
        #expect(!CanvasSvg.isSvg(name: "diagram.png", data: valid))
        #expect(!CanvasSvg.isSvg(name: "corrupt.svg", data: Data([0x89, 0x50, 0x4E, 0x47])))
    }

    @Test func `canvas markup composites freehand ink strokes onto a frozen snapshot`() async throws {
        let basePng = try makePNG(width: 200, height: 120)
        let frozen = try #require(await CanvasPicture.decoder.decode(basePng))
        let stroke = CanvasMarkupStroke(
            points: [CGPoint(x: 0.1, y: 0.5), CGPoint(x: 0.5, y: 0.5), CGPoint(x: 0.9, y: 0.5)],
            color: .red,
            widthFraction: 0.02,
        )
        let compositedData = try #require(CanvasMarkupRenderer.composite(base: frozen, strokes: [stroke]))
        #expect(compositedData != basePng)
        let decoded = try #require(await CanvasPicture.decoder.decode(compositedData))
        #expect(decoded.width == 200 && decoded.height == 120)
    }
#endif
