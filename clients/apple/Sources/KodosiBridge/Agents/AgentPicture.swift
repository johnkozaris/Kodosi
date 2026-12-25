import CoreGraphics
import Foundation
import ImageIO
import KodosiKit
import UniformTypeIdentifiers

public enum AgentPicture {
    /// Larger than any window shows.
    public static let shownSide = 4096

    @concurrent
    public static func ready(_ data: Data) async -> Data? {
        guard data.count <= Int(KODOSI_FILE_MAX_BYTES), let source = CGImageSourceCreateWithData(data as CFData, nil),
              let properties = CGImageSourceCopyPropertiesAtIndex(source, 0, nil) as? [CFString: Any],
              let width = properties[kCGImagePropertyPixelWidth] as? Int,
              let height = properties[kCGImagePropertyPixelHeight] as? Int
        else { return nil }
        let head = [UInt8](data.prefix(Int(KODOSI_PICTURE_HEAD_BYTES)))
        let side = kodosi_picture_side(head, UInt(head.count), UInt32(clamping: width), UInt32(clamping: height), UInt64(data.count))
        let alpha = properties[kCGImagePropertyHasAlpha] as? Bool == true
        return side == 0 ? data : encoded(source, side: Int(side), alpha: alpha)
    }

    @concurrent
    public static func ready(_ image: CGImage) async -> Data? {
        guard let data = encoded(image, png: true) else { return nil }
        return await ready(data)
    }

    /// The picture upright, and at most this large.
    @concurrent
    public static func image(of data: Data, side: Int) async -> CGImage? {
        CGImageSourceCreateWithData(data as CFData, nil).flatMap { upright($0, side: side) }
    }

    @concurrent
    public static func withFiles(_ pictures: [Data], _ send: @Sendable ([URL]) async throws -> Void) async throws {
        var files: [URL] = []
        defer { FileCopy.remove(files) }
        for picture in pictures {
            try Task.checkCancellation()
            do {
                try files.append(FileCopy.stage(named: "picture") { try $0.write(contentsOf: picture) })
            } catch {
                throw RuntimeError.notSent(error.localizedDescription)
            }
        }
        try await send(files)
    }

    static func encoded(_ source: CGImageSource, side: Int, alpha: Bool) -> Data? {
        var side = side
        var png = alpha
        while side > 0, let image = upright(source, side: side) {
            guard let data = encoded(image, png: png) else { return nil }
            if data.count <= Int(KODOSI_PICTURE_MAX_BYTES) {
                return data
            }
            if png, opaque(image) {
                png = false
            } else {
                side = side * 3 / 4
            }
        }
        return nil
    }

    private static func encoded(_ image: CGImage, png: Bool) -> Data? {
        let data = NSMutableData()
        let type = png ? UTType.png : UTType.jpeg
        guard let destination = CGImageDestinationCreateWithData(data, type.identifier as CFString, 1, nil) else { return nil }
        let quality = [kCGImageDestinationLossyCompressionQuality: Double(KODOSI_PICTURE_QUALITY) / 100] as CFDictionary
        CGImageDestinationAddImage(destination, image, png ? nil : quality)
        return CGImageDestinationFinalize(destination) ? data as Data : nil
    }

    private static func opaque(_ image: CGImage) -> Bool {
        let (width, height) = (image.width, image.height)
        guard let context = CGContext(data: nil, width: width, height: height, bitsPerComponent: 8, bytesPerRow: width * 4,
                                      space: CGColorSpaceCreateDeviceRGB(), bitmapInfo: CGImageAlphaInfo.premultipliedLast.rawValue)
        else { return false }
        let all = CGRect(x: 0, y: 0, width: width, height: height)
        context.clear(all)
        context.draw(image, in: all)
        guard let pixels = context.data?.bindMemory(to: UInt8.self, capacity: width * height * 4) else { return false }
        return stride(from: 3, to: width * height * 4, by: 4).allSatisfy { pixels[$0] == .max }
    }

    static func upright(_ source: CGImageSource, side: Int) -> CGImage? {
        CGImageSourceCreateThumbnailAtIndex(source, 0, [
            kCGImageSourceCreateThumbnailFromImageAlways: true, kCGImageSourceThumbnailMaxPixelSize: side,
            kCGImageSourceCreateThumbnailWithTransform: true, kCGImageSourceShouldCacheImmediately: true,
        ] as CFDictionary)
    }
}
