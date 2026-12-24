import AVFAudio
import CoreGraphics
import Foundation
@testable import KodosiBridge
import Synchronization
import Testing

struct ScreenDisplay: VideoDisplay {
    static let sequence: [UInt8] = [
        0, 0, 0, 1, 0x27, 0x64, 0x0C, 0x2A, 0xAC, 0x13, 0x14, 0x50,
        0x1E, 0, 0x89, 0xF9, 0x66, 0xA0, 0x20, 0x20, 0x20, 0xF0, 0x80, 0x42, 0x58,
    ]
    static let slice: [UInt8] = [0, 0, 0, 1, 0x25, 0xB8, 0, 0x40]
    static let frame = sequence + [0, 0, 0, 1, 0x28, 0xEE, 0x3C, 0xB0] + slice

    var accepted: @Sendable () -> Bool = { true }

    func enqueue(_: VideoSample) -> Bool {
        accepted()
    }

    func detail(_: VideoPatch) {}

    func stop() {}
}

@MainActor
struct VideoChannelTests {
    private let channel = VideoChannel<String>()
    private let link = DocumentLink(commands: CommandSink(), session: "desktop", key: "screen")

    private func frame(x: CGFloat = 20) throws -> Bool {
        try ScreenDisplay.frame.withUnsafeBytes { buffer in
            let region = CGRect(x: x, y: 30, width: 640, height: 360)
            return try #require(link.video).frame(#require(VideoFrame(codec: 0, region: region, bytes: buffer)))
        }
    }

    @Test func `callbacks from an earlier connection cannot affect the next canvas`() async throws {
        _ = try #require(await channel.start(link))
        let old = try #require(link.video)
        let news = link.onNews
        channel.stop()
        let fresh = DocumentLink(commands: CommandSink(), session: "desktop", key: "screen")
        let events = try #require(await channel.start(fresh))
        old.stale(true)
        old.message(Data(#""old""#.utf8))
        news(.closed(failed: false))
        fresh.video?.message(Data(#""current""#.utf8))
        channel.stop()
        var messages: [String] = []
        for await event in events {
            if case let .message(message) = event {
                messages.append(message)
            } else {
                Issue.record("An old link changed the new canvas")
            }
        }
        #expect(messages == ["current"])
    }

    @Test func `a delayed draw from an earlier writer cannot open the new input gate`() async throws {
        final class Display: VideoDisplay {
            let pending = Mutex<[@Sendable () -> Void]>([])
            func enqueue(_ sample: VideoSample) -> Bool {
                if let drawn = sample.drawn { pending.withLock { $0.append(drawn) } }
                return true
            }

            func detail(_: VideoPatch) {}

            func stop() {}
        }
        let display = Display()
        let events = try #require(await channel.start(link, turn: { UInt64($0) }))
        channel.show(on: 1, display)
        link.video?.message(Data(#""2""#.utf8))
        #expect(try frame(x: 1))
        link.video?.message(Data(#""4""#.utf8))
        #expect(try frame(x: 2))
        let pending = display.pending.withLock { $0 }
        try #require(pending.count == 2)
        pending[0]()
        link.video?.message(Data(#""waiting""#.utf8))
        pending[1]()
        channel.stop()
        var received: [String] = []
        for await event in events {
            switch event {
            case let .shown(_, region): received.append("drawn \(Int(region?.minX ?? 0))")
            case let .message(value): received.append(value)
            default: Issue.record("Unexpected event")
            }
        }
        #expect(received == ["2", "4", "waiting", "drawn 2"])
    }
}
