import KodosiBridge
import SwiftUI

/// What a canvas shows now, for those who draw on it.
struct CanvasStill {
    let data: Data
    var mime = "image/png"
    /// Its first line on the page, and the boxes of what hangs over it.
    var top = 0.0
    var over: [[Double]] = []

    var fields: [String: Any] {
        ["mime": mime, "data": data.base64EncodedString(), "top": top, "over": over]
    }
}

/// The page, document or picture that a still is of, in its own pixels.
struct MarkedPlace {
    /// The version of the file, or the page in the browser.
    enum Shows {
        case revision(UInt64)
        case address(String)
    }

    let shows: Shows
    /// The size of one view.
    let size: CGSize
    /// The height of all of the page. A thing that does not scroll is one view.
    var whole: Double?

    var fields: [String: Any] {
        let shows: [String: Any] = switch shows {
        case let .revision(revision): ["revision": revision]
        case let .address(address): ["address": address]
        }
        return ["shows": shows, "width": size.width, "height": size.height, "whole": whole ?? size.height]
    }
}

/// Something on a canvas that makes pictures of itself, so that people can draw on them.
@MainActor
protocol MarksCamera {
    /// How far below its top the thing begins, when it has a bar of its own.
    func top() async -> CGFloat
    /// What the person sees now. The thing begins so far `left` in its view.
    func see(from left: CGFloat) async throws -> (place: MarkedPlace, still: CanvasStill)
    /// The view that begins at this line, as long as the page is the same.
    func part(_ line: Double) async -> CanvasStill?
    /// The page goes on at this line, or where it was.
    func rest(_ line: Double?) async
}

/// Most things are one view, without a bar above it.
extension MarksCamera {
    func top() async -> CGFloat { 0 }
    func part(_: Double) async -> CanvasStill? { nil }
    func rest(_: Double?) async {}
}

/// A picture on the canvas, or one that the browser takes of its page.
struct PictureCamera: MarksCamera {
    let shows: MarkedPlace.Shows
    let picture: () async throws -> Data

    func see(from _: CGFloat) async throws -> (place: MarkedPlace, still: CanvasStill) {
        guard let (data, mime, size) = try await AgentPicture.still(of: picture()) else { throw CanvasError.unreadable }
        return (MarkedPlace(shows: shows, size: size), CanvasStill(data: data, mime: mime))
    }
}
