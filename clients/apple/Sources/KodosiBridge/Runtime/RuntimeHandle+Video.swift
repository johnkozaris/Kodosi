import CoreGraphics
import Foundation
import KodosiKit
import os

extension RuntimeHandle {
    static let onVideoFrame: kodosi_video_frame_cb_t = { pipe, frame, ud in
        autoreleasepool {
            guard let pipe, let frame, let runtime = resolve(ud) else { return Int32(KODOSI_VIDEO_TAKEN) }
            let given = frame.pointee
            let region = given.region.map { part in
                CGRect(x: CGFloat(part.pointee.x), y: CGFloat(part.pointee.y),
                       width: CGFloat(part.pointee.width), height: CGFloat(part.pointee.height))
            }
            let bytes = UnsafeRawBufferPointer(start: given.data, count: Int(given.length))
            guard let picture = VideoFrame(codec: given.codec, region: region, bytes: bytes),
                  runtime.videoPipes[String(cString: pipe)]?.frame(picture) != false
            else { return Int32(KODOSI_VIDEO_FAILED) }
            return Int32(KODOSI_VIDEO_TAKEN)
        }
    }

    static let onVideoMessage: kodosi_video_message_cb_t = { pipe, json, len, ud in
        autoreleasepool {
            guard let pipe, let json, let runtime = resolve(ud) else { return }
            runtime.videoPipes[String(cString: pipe)]?.message(Data(bytes: json, count: Int(len)))
        }
    }

    static let onVideoDetail: kodosi_video_detail_cb_t = { pipe, detail, ud in
        guard let pipe, let detail, let runtime = resolve(ud) else { return }
        runtime.videoPipes[String(cString: pipe)]?.detail(VideoPatch(detail.pointee))
    }

    static let onVideoSound: kodosi_video_sound_cb_t = { pipe, stream, samples, count, ud in
        guard let pipe, let samples, count == 960, let runtime = resolve(ud) else { return }
        runtime.videoPipes[String(cString: pipe)]?.sound(stream, UnsafeBufferPointer(start: samples, count: Int(count)))
    }

    static let onVideoStale: kodosi_video_stale_cb_t = { pipe, stale, ud in
        autoreleasepool {
            guard let pipe, let runtime = resolve(ud) else { return }
            runtime.videoPipes[String(cString: pipe)]?.stale(stale)
        }
    }
}

private extension VideoPatch {
    init(_ detail: kodosi_video_detail_t) {
        let places = UnsafeBufferPointer(start: detail.places, count: Int(detail.place_count)).map(Place.init)
        width = Int(detail.width)
        height = Int(detail.height)
        change = switch Int32(detail.kind) {
        case KODOSI_DETAIL_EXACT: .exact(Place(detail.area), parts: places, png: Data(bytes: detail.png, count: Int(detail.length)))
        case KODOSI_DETAIL_CLEAR: .clear(places)
        default: .reset
        }
    }
}

private extension VideoPatch.Place {
    init(_ place: kodosi_video_place_t) {
        self.init(x: Int(place.x), y: Int(place.y), width: Int(place.width), height: Int(place.height))
    }
}

extension RuntimeHandle: VideoWatching {
    func watch(_ pipe: String) {
        video(pipe, "watch") { kodosi_video_watch($0, $1) }
    }

    func restart(_ pipe: String) {
        video(pipe, "restart") { kodosi_video_restart($0, $1) }
    }

    func unwatch(_ pipe: String) {
        guard let life = currentLife else { return }
        DispatchQueue.global(qos: .userInitiated).async { [self] in
            video(pipe, "unwatch", in: life) { kodosi_video_unwatch($0, $1) }
        }
    }

    private func video(_ pipe: String, _ act: String, in life: UInt64? = nil, _ call: (UnsafeMutableRawPointer, UnsafePointer<CChar>) -> Int32) {
        let result = self.call(in: life) { handle in
            pipe.withCString { call(handle, $0) }
        }
        if let result, result != Int32(KODOSI_FFI_OK), result != Int32(KODOSI_FFI_SESSION_NOT_FOUND) {
            Logger.runtime.error("video \(act, privacy: .public) of a pipe failed: \(result)")
        }
    }
}
