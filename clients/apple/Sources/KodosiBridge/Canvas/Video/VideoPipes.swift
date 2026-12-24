import CoreGraphics
import Foundation
import Synchronization

public struct VideoFrame {
    let codec: VideoCodec
    let region: CGRect?
    let bytes: UnsafeRawBufferPointer

    init?(codec: UInt8, region: CGRect?, bytes: UnsafeRawBufferPointer) {
        guard let codec = VideoCodec(rawValue: codec) else { return nil }
        self.codec = codec
        self.region = region
        self.bytes = bytes
    }
}

/// What changes in the exact pixels that lie over the video.
public struct VideoPatch: Sendable {
    public struct Place: Sendable {
        public let x: Int
        public let y: Int
        public let width: Int
        public let height: Int
    }

    public enum Change: Sendable {
        /// The PNG has the pixels of the area. Only these parts of it show, or all of it if there are none.
        case exact(Place, parts: [Place], png: Data)
        /// These places show the video again.
        case clear([Place])
        /// So does the whole picture.
        case reset
    }

    /// The size of the picture that it belongs to.
    public let width: Int
    public let height: Int
    public let change: Change
}

/// What a pipe's video goes to. The runtime calls it on its own threads.
protocol VideoReceiver: AnyObject, Sendable {
    /// False when the picture could not be shown.
    func frame(_ frame: VideoFrame) -> Bool
    func detail(_ patch: VideoPatch)
    func message(_ json: Data)
    func sound(_ stream: UInt32, _ samples: UnsafeBufferPointer<Int16>)
    func stale(_ stale: Bool)
}

/// Starts and ends the video of a pipe.
protocol VideoWatching: AnyObject, Sendable {
    func watch(_ pipe: String)
    func restart(_ pipe: String)
    func unwatch(_ pipe: String)
}

/// The pipes with video that this device has open, and what listens to each.
public final class VideoPipes: Sendable {
    private struct Watched {
        weak var receiver: any VideoReceiver?
    }

    private struct State {
        var watched: [String: Watched] = [:]
        weak var runtime: any VideoWatching?
    }

    private let state = Mutex(State())

    public init() {}

    func attach(_ runtime: any VideoWatching) {
        state.withLock { $0.runtime = runtime }
    }

    subscript(pipe: String) -> any VideoReceiver? {
        state.withLock { $0.watched[pipe]?.receiver }
    }

    func watch(_ pipe: String, by receiver: any VideoReceiver) {
        state.withLock { state in
            state.watched[pipe] = Watched(receiver: receiver)
            return state.runtime
        }?.watch(pipe)
    }

    func restart(_ pipe: String) {
        state.withLock { $0.runtime }?.restart(pipe)
    }

    func unwatch(_ pipe: String) {
        state.withLock { state in
            state.watched[pipe] = nil
            return state.runtime
        }?.unwatch(pipe)
    }
}
