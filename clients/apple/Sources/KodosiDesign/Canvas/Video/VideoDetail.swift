import CoreGraphics
import Foundation
import ImageIO
import KodosiBridge
import Metal

struct VideoDetail {
    struct Batch {
        var reset = false
        var changes: [Change] = []
    }

    /// A place that gets these pixels, in all of it or only in these parts. Without pixels it shows the video again.
    struct Change {
        let place: VideoPatch.Place
        var parts: [VideoPatch.Place] = []
        var png: Data?
    }

    /// What belongs to the picture that is being decoded.
    private var incoming: VideoPatch?
    /// The size of the picture that shows, while it takes exact pixels.
    private var width = 0
    private var height = 0
    private var batch = Batch()
    private var waiting = 0

    mutating func receive(_ patch: VideoPatch) -> Bool {
        guard case let .exact(place, parts, png) = patch.change else {
            incoming = patch
            return false
        }
        guard patch.width == width, patch.height == height,
              batch.changes.count < 256, waiting + png.count <= 4 * 1024 * 1024 else { return false }
        batch.changes.append(Change(place: place, parts: parts, png: png))
        waiting += png.count
        return true
    }

    mutating func decoded(width: Int, height: Int) {
        defer { incoming = nil }
        guard let incoming, incoming.width == width, incoming.height == height else {
            stop()
            return
        }
        let resized = width != self.width || height != self.height
        (self.width, self.height) = (width, height)
        guard !resized, case let .clear(places) = incoming.change, batch.changes.count + places.count <= 512,
              places.reduce(0, { $0 + $1.width * $1.height }) < width * height
        else {
            clear()
            return
        }
        batch.changes += places.map { Change(place: $0) }
    }

    mutating func take() -> Batch {
        defer {
            batch = Batch()
            waiting = 0
        }
        return batch
    }

    mutating func stop() {
        incoming = nil
        (width, height) = (0, 0)
        clear()
    }

    private mutating func clear() {
        batch = Batch(reset: true)
        waiting = 0
    }
}

final class VideoDetailTexture {
    typealias Texture = any MTLTexture
    private typealias Buffer = any MTLBuffer
    private var texture: Texture?
    private var transparent: Buffer?

    func stop() {
        texture = nil
        transparent = nil
    }

    func apply(_ batch: VideoDetail.Batch, size: CGSize, commands: any MTLCommandBuffer) -> Texture? {
        if batch.reset || texture?.width != Int(size.width) || texture?.height != Int(size.height) {
            texture = nil
        }
        guard !batch.changes.isEmpty else { return texture }
        if texture == nil {
            guard batch.changes.contains(where: { $0.png != nil }) else { return nil }
            let description = MTLTextureDescriptor.texture2DDescriptor(
                pixelFormat: .bgra8Unorm, width: Int(size.width), height: Int(size.height), mipmapped: false,
            )
            description.storageMode = .private
            description.usage = [.renderTarget, .shaderRead]
            guard let fresh = commands.device.makeTexture(descriptor: description) else { return nil }
            let pass = MTLRenderPassDescriptor()
            pass.colorAttachments[0].texture = fresh
            pass.colorAttachments[0].loadAction = .clear
            pass.colorAttachments[0].storeAction = .store
            pass.colorAttachments[0].clearColor = MTLClearColor(red: 0, green: 0, blue: 0, alpha: 0)
            guard let encoder = commands.makeRenderCommandEncoder(descriptor: pass) else { return nil }
            encoder.endEncoding()
            texture = fresh
        }
        guard let texture, let blit = commands.makeBlitCommandEncoder() else {
            texture = nil
            return nil
        }
        defer { blit.endEncoding() }
        for change in batch.changes {
            guard write(change, to: texture, with: blit) else {
                self.texture = nil
                return nil
            }
        }
        return texture
    }

    private func write(_ change: VideoDetail.Change, to texture: Texture, with blit: any MTLBlitCommandEncoder) -> Bool {
        let device = texture.device
        let place = change.place
        let stride = (place.width * 4 + 255) & ~255
        let buffer: Buffer
        if let png = change.png {
            guard let source = CGImageSourceCreateWithData(png as CFData, nil),
                  let image = CGImageSourceCreateImageAtIndex(source, 0, nil),
                  image.width == place.width, image.height == place.height,
                  let staging = device.makeBuffer(length: stride * place.height, options: .storageModeShared),
                  let space = CGColorSpace(name: CGColorSpace.sRGB),
                  let context = CGContext(
                      data: staging.contents(), width: place.width, height: place.height, bitsPerComponent: 8,
                      bytesPerRow: stride, space: space,
                      bitmapInfo: CGBitmapInfo.byteOrder32Little.rawValue | CGImageAlphaInfo.premultipliedFirst.rawValue,
                  ) else { return false }
            context.draw(image, in: CGRect(x: 0, y: 0, width: place.width, height: place.height))
            buffer = staging
        } else {
            if transparent == nil {
                let empty = device.makeBuffer(length: 256 * 1024, options: .storageModeShared)
                if let empty { memset(empty.contents(), 0, empty.length) }
                transparent = empty
            }
            guard let transparent else { return false }
            buffer = transparent
        }
        for part in change.parts {
            blit.copy(
                from: buffer, sourceOffset: part.y * stride + part.x * 4, sourceBytesPerRow: stride, sourceBytesPerImage: 0,
                sourceSize: MTLSize(width: part.width, height: part.height, depth: 1),
                to: texture, destinationSlice: 0, destinationLevel: 0,
                destinationOrigin: MTLOrigin(x: place.x + part.x, y: place.y + part.y, z: 0),
            )
        }
        guard change.parts.isEmpty else { return true }
        var row = 0
        while row < place.height {
            let rows = min(buffer.length / stride, place.height - row)
            blit.copy(
                from: buffer, sourceOffset: 0, sourceBytesPerRow: stride, sourceBytesPerImage: stride * rows,
                sourceSize: MTLSize(width: place.width, height: rows, depth: 1),
                to: texture, destinationSlice: 0, destinationLevel: 0,
                destinationOrigin: MTLOrigin(x: place.x, y: place.y + row, z: 0),
            )
            row += rows
        }
        return true
    }
}
