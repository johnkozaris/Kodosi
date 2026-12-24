import CoreGraphics
import CoreMedia
import CoreVideo
import Foundation
import Synchronization
import VideoToolbox

public enum VideoPicture: Sendable {
    case waiting
    case live
    case kept

    func stale(_ stale: Bool) -> Self {
        switch (self, stale) {
        case (.live, true): .kept
        case (.kept, false): .live
        default: self
        }
    }
}

public enum VideoShowing: Equatable, Sendable {
    case away(VideoAway)
    case failed
    case live
    case resting
    case opening
}

public enum VideoAway: Equatable, Sendable {
    case sharingOff
    case offline
    case locked
    case anotherAccount
    case asleep
    case unrecorded
}

public struct VideoStill: Sendable {
    public let buffer: CVReadOnlyPixelBuffer
    public let region: CGRect?

    public init(buffer: CVReadOnlyPixelBuffer, region: CGRect?) {
        self.buffer = buffer
        self.region = region
    }
}

public struct VideoSample {
    public let buffer: CMSampleBuffer
    public let region: CGRect?
    public let drawn: (@Sendable () -> Void)?
}

public protocol VideoDisplay: Sendable {
    func enqueue(_ sample: VideoSample) -> Bool
    func detail(_ patch: VideoPatch)
    func stop()
}

/// Plays the video of one link at a time in one view, and tells what else comes with it.
final class VideoChannel<Message: Decodable & Sendable>: Sendable {
    enum Heard: Sendable {
        case news(DocumentLink.News)
        case message(Message)
        case shown(Int, CGRect?)
        case stale(Bool)
    }

    private final class Playback: VideoReceiver {
        let link: DocumentLink
        let teller: AsyncStream<Heard>.Continuation
        let samples = Mutex(VideoSamples())
        private weak let channel: VideoChannel?
        private let turn: @Sendable (Message) -> UInt64?

        init(_ link: DocumentLink, _ teller: AsyncStream<Heard>.Continuation, in channel: VideoChannel,
             turn: @escaping @Sendable (Message) -> UInt64?)
        {
            self.link = link
            self.teller = teller
            self.channel = channel
            self.turn = turn
        }

        func news(_ news: DocumentLink.News) {
            if case .lost = news {
                channel?.rest(self)
            }
            teller.yield(.news(news))
        }

        func frame(_ frame: VideoFrame) -> Bool {
            channel?.frame(frame, on: self) ?? true
        }

        func detail(_ patch: VideoPatch) {
            samples.withLock { _ in channel?.state(of: self)?.display?.detail(patch) }
        }

        func message(_ json: Data) {
            guard let message = try? JSONDecoder().decode(Message.self, from: json) else { return }
            guard let turn = turn(message) else {
                teller.yield(.message(message))
                return
            }
            channel?.change(self) { state in
                if state.turn != turn {
                    state.turn = turn
                    state.draw += 1
                    state.shown = false
                }
                teller.yield(.message(message))
            }
        }

        func sound(_ stream: UInt32, _ samples: UnsafeBufferPointer<Int16>) {
            channel?.state(of: self)?.listener?.receive(stream, samples)
        }

        func stale(_ stale: Bool) {
            if stale {
                channel?.rest(self)
            }
            teller.yield(.stale(stale))
        }
    }

    private struct State {
        var playback: Playback?
        var display: any VideoDisplay?
        weak var listener: BrowserSound?
        var surface = 0
        var shown = false
        var turn: UInt64?
        var draw = 0
        var region: CGRect?
    }

    private let state = Mutex(State())

    @MainActor private var stopping = false
    @MainActor private var waiting: [UUID: AsyncStream<Void>.Continuation] = [:]

    @MainActor
    func start(_ link: DocumentLink, turn: @escaping @Sendable (Message) -> UInt64? = { _ in nil }) async -> AsyncStream<Heard>? {
        while !Task.isCancelled, stopping || state.withLock({ $0.playback != nil }) {
            let id = UUID()
            let (end, release) = AsyncStream<Void>.makeStream()
            waiting[id] = release
            for await _ in end {}
            waiting[id] = nil
        }
        guard !Task.isCancelled else { return nil }
        let (heard, teller) = AsyncStream.makeStream(of: Heard.self)
        let playback = Playback(link, teller, in: self, turn: turn)
        state.withLock { $0.playback = playback }
        link.onNews = { [weak playback] in playback?.news($0) }
        link.video = playback
        return heard
    }

    /// Nil once another link plays, or none.
    private func state(of playback: Playback) -> State? {
        state.withLock { $0.playback === playback ? $0 : nil }
    }

    private func change(_ playback: Playback, _ body: (inout State) -> Void) {
        state.withLock { state in
            if state.playback === playback { body(&state) }
        }
    }

    @MainActor
    func stop() {
        let (playback, display) = state.withLock { state in
            defer {
                state.playback = nil
                state.shown = false
                state.turn = nil
            }
            return (state.playback, state.display)
        }
        guard let playback else { return }
        playback.teller.finish()
        playback.link.close()
        guard let display else {
            stopped()
            return
        }
        stopping = true
        Task.detached(priority: .userInitiated) { [self] in
            playback.samples.withLock { _ in display.stop() }
            await stopped()
        }
    }

    @MainActor
    private func stopped() {
        stopping = false
        for release in waiting.values {
            release.finish()
        }
    }

    func show(on surface: Int, _ display: any VideoDisplay) {
        state.withLock { state in
            state.display = display
            if state.surface != surface {
                state.surface = surface
                state.shown = false
            }
        }
    }

    func hide() {
        state.withLock { state in
            state.display = nil
            state.shown = false
            state.draw += 1
        }
    }

    func restart() {
        state.withLock { $0.playback }?.link.restartVideo()
    }

    func rest() {
        state.withLock { state in
            state.shown = false
            state.draw += 1
        }
    }

    private func rest(_ playback: Playback) {
        change(playback) { state in
            state.shown = false
            state.draw += 1
        }
    }

    func listen(_ listener: BrowserSound?) {
        state.withLock { $0.listener = listener }
    }

    func post(_ message: JSONValue, motion: Bool = false) {
        guard let body = message.encoded() else { return }
        state.withLock { $0.playback }?.link.send(Data([0]) + body, motion: motion)
    }

    private func frame(_ frame: VideoFrame, on playback: Playback) -> Bool {
        playback.samples.withLock { samples in
            let (display, surface, draw, needsDraw) = state.withLock { state in
                (state.playback === playback ? state.display : nil, state.surface, state.draw, !state.shown && (state.turn ?? 0) > 0)
            }
            guard let display else { return true }
            let region = frame.region
            let drawn: (@Sendable () -> Void)? = if needsDraw {
                { [weak self, weak playback] in
                    guard let playback else { return }
                    self?.showed(playback, surface: surface, draw: draw, region: region)
                }
            } else {
                nil
            }
            guard let sample = samples.sample(of: frame.bytes, codec: frame.codec),
                  display.enqueue(VideoSample(buffer: sample, region: region, drawn: drawn))
            else { return false }
            if !needsDraw { showed(playback, surface: surface, draw: draw, region: region) }
            return true
        }
    }

    private func showed(_ playback: Playback, surface: Int, draw: Int, region: CGRect?) {
        change(playback) { state in
            guard state.display != nil, state.surface == surface, state.draw == draw,
                  !state.shown || region != state.region else { return }
            state.shown = true
            state.region = region
            playback.teller.yield(.shown(surface, region))
        }
    }
}

/// What this device decodes.
enum DeviceDecoder {
    static let json: JSONValue = [
        ["codec": "h264", "hardware": .bool(VTIsHardwareDecodeSupported(kCMVideoCodecType_H264)), "detail": true],
        ["codec": "hevc", "hardware": .bool(VTIsHardwareDecodeSupported(kCMVideoCodecType_HEVC)), "detail": true],
    ]
}

struct VideoSize: Equatable {
    let width: Int
    let height: Int
    let scale: Double

    init(_ size: CGSize, scale: CGFloat, hot: Bool) {
        width = Int(size.width)
        height = Int(size.height)
        self.scale = Double(hot ? max(1, scale / 2) : scale)
    }

    var json: JSONValue { ["width": .int(Int64(width)), "height": .int(Int64(height)), "scale": .double(scale)] }
}
