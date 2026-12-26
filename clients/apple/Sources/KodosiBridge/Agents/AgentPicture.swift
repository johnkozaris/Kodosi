import CoreGraphics
import Foundation
import ImageIO
import KodosiKit
import UniformTypeIdentifiers

public enum AgentPicture {
    /// The longer side of a picture of this size as it shows, with at most as many pixels as a square of 4096. That is
    /// larger than any window, and a long picture stays sharp. No layer can be longer than 16384.
    static func shownSide(_ width: Int, _ height: Int) -> Int {
        let (long, short) = (Double(max(width, height)), Double(min(width, height)))
        return Int(min(long, 4096 * (long / short).squareRoot(), 16384))
    }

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

    /// The picture upright, and no larger than it has to be to fill a square with this side.
    @concurrent
    public static func image(of data: Data, filling side: Int) async -> CGImage? {
        guard let source = CGImageSourceCreateWithData(data as CFData, nil),
              let properties = CGImageSourceCopyPropertiesAtIndex(source, 0, nil) as? [CFString: Any],
              let width = properties[kCGImagePropertyPixelWidth] as? Int, let height = properties[kCGImagePropertyPixelHeight] as? Int,
              width > 0, height > 0
        else { return nil }
        return upright(source, side: side * max(width, height) / min(width, height))
    }

    /// A still picture as every web view reads it, upright, with its kind and its size in pixels.
    @concurrent
    public static func still(of data: Data) async -> (data: Data, mime: String, size: CGSize)? {
        guard let source = CGImageSourceCreateWithData(data as CFData, nil), let kind = CGImageSourceGetType(source) as String?,
              let properties = CGImageSourceCopyPropertiesAtIndex(source, 0, nil) as? [CFString: Any],
              let width = properties[kCGImagePropertyPixelWidth] as? Int, let height = properties[kCGImagePropertyPixelHeight] as? Int
        else { return nil }
        let type = [UTType.png, .jpeg, .webP].first { $0.identifier == kind }
        let turned = properties[kCGImagePropertyOrientation] as? Int ?? 1 != 1
        let side = shownSide(width, height)
        if let mime = type?.preferredMIMEType, !turned, CGImageSourceGetCount(source) == 1, max(width, height) <= side {
            return (data, mime, CGSize(width: width, height: height))
        }
        let photo = type == .jpeg
        guard let image = upright(source, side: side), let data = encoded(image, png: !photo) else { return nil }
        return (data, photo ? "image/jpeg" : "image/png", CGSize(width: image.width, height: image.height))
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
