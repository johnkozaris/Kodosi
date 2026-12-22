import CoreGraphics
import Foundation
@testable import KodosiBridge
@testable import KodosiDesign
import KodosiKit
import Observation
import Testing

func documentEvent(_ type: String, _ fields: [String: Any]) throws -> RuntimeEvent {
    var payload = fields
    payload["type"] = type
    payload["accountEpoch"] = 0
    payload["accountUserId"] = NSNull()
    return try JSONDecoder().decode(RuntimeEvent.self, from: JSONSerialization.data(withJSONObject: payload))
}

@MainActor
func waitForUpdate(_ ready: @escaping @MainActor () -> Bool) async throws {
    let changes = Observations { ready() }
    for await updated in changes where updated { return }
    throw CancellationError()
}

@MainActor
func opened(_ command: [String: Any], on commands: CommandSink, in links: DocumentLinks) throws -> String {
    let pipe = try #require(command["pipe"] as? String)
    let reply = try documentEvent("document.result", ["operation": "document.open", "requestId": #require(command["requestId"])])
    commands.receive(reply)
    try links.receive(documentEvent("document.opened", ["pipe": pipe]))
    return pipe
}

/// A canvas whose runtime is the test: it answers what the app asks and reads what the app sends.
@MainActor
struct CanvasRig {
    let log: ProjectCommandLog
    let commands: CommandSink
    let video = VideoPipes()
    let store: CanvasStore

    init() {
        let log = ProjectCommandLog()
        self.log = log
        commands = CommandSink { data in
            RuntimeContract.verify(data)
            log.append(data)
            return 0
        }
        store = canvasStore(commands: commands, videoPipes: video)
    }

    func open() async throws -> String {
        try await opened(log.next("document.open"), on: commands, in: store.links)
    }

    /// What the app sent through a picture's pipe, if anything.
    func sent() throws -> [String: Any]? {
        guard let message = log.take("document.send")?["data"] as? String else { return nil }
        return try JSONSerialization.jsonObject(with: #require(Data(base64Encoded: message)).dropFirst()) as? [String: Any]
    }

    func input() throws -> [String: Any]? {
        try sent()?["input"] as? [String: Any]
    }

    func picture(on pipe: String) throws {
        let shown = try ScreenDisplay.frame.withUnsafeBytes { bytes in
            try video[pipe]?.frame(#require(VideoFrame(codec: 0, region: nil, bytes: bytes)))
        }
        #expect(shown == true)
    }
}

@MainActor
@Test(.timeLimit(.minutes(1)), arguments: [1, 2, 3])
func `a rejected part retires the whole pipe before another edit can complete the broken frame`(part: Int) async throws {
    let rig = CanvasRig()
    let log = rig.log
    let link = try rig.store.document(canvasFile("draft"), in: "session")
    defer { link.close() }
    nonisolated(unsafe) var news: [DocumentLink.News] = []
    link.onNews = { news.append($0) }
    let opening = Task { try await link.open() }
    let old = try await rig.open()
    try await opening.value

    var attempt = 0
    rig.commands.transport = { data in
        log.append(data)
        return MainActor.assumeIsolated {
            attempt += 1
            return attempt == part || attempt == part + 1 ? Int32(KODOSI_FFI_BUSY) : 0
        }
    }
    #expect(!link.send(Data(repeating: 1, count: 2 * 256 * 1024 + 1)))
    #expect(!link.send(Data([2])))
    for index in 1 ... part {
        #expect(log.take("document.send")?["more"] as? Bool == (index < 3))
    }
    #expect(log.take("document.send") == nil)
    let reopening = try await log.next("document.open")
    try rig.store.links.receive(documentEvent("document.opened", ["pipe": old]))
    #expect(!link.send(Data([3])))
    let fresh = try opened(reopening, on: rig.commands, in: rig.store.links)
    #expect(fresh != old && news == [.open, .lost(nil), .open])
    #expect(link.send(Data([4])))
    #expect(log.take("document.send")?["pipe"] as? String == fresh)
}

@MainActor
@Test(.timeLimit(.minutes(1))) func `words and clicks reach a screen only while the person sees it as it is now`() async throws {
    let rig = CanvasRig()
    let session = try canvasTerminal(canvas: ["screen": ["shared": true]])
    rig.store.observe([session])
    let feed = rig.store.screenFeed(session.id)
    let watching = Task { await feed.watch() }
    defer { watching.cancel() }
    let pipe = try await rig.open()
    _ = try await rig.log.next("document.send")
    rig.video[pipe]?.message(Data(#"""
    {"source":{"kind":"display","id":2},"width":640,"height":480,"pointer":{"x":1,"y":10,"shape":1},
     "access":{"screen":true,"input":true},"control":true}
    """#.utf8))
    try await waitForUpdate { feed.pointer != nil }
    let surface = NSObject()
    feed.show(on: surface, ScreenDisplay())
    defer { feed.hide(from: surface) }
    try rig.picture(on: pipe)
    try await waitForUpdate { feed.showing == .live }
    feed.send(.mouse(.mousePressed, x: 20, y: 10, button: .left))
    feed.send(.key(.keyDown, key: "a", code: "KeyA"))
    #expect(try rig.input() != nil && rig.input() != nil)

    rig.video[pipe]?.stale(true)
    try await waitForUpdate { feed.showing == .resting }
    feed.send(.text("not visible"))
    feed.send(.key(.keyDown, key: "b", code: "KeyB"))
    feed.send(.mouse(.mousePressed, x: 40, y: 10, button: .right))
    feed.paste("clipboard")
    #expect(rig.log.take("document.send") == nil)
    feed.send(.mouse(.mouseReleased, x: 20, y: 10, button: .left))
    feed.send(.key(.keyUp, key: "a", code: "KeyA"))
    #expect(try rig.input()?["action"] as? String == "release")
    #expect(try rig.input()?["action"] as? String == "up")

    rig.video[pipe]?.stale(false)
    try await waitForUpdate { feed.showing == .live }
    for text in ["cut\0here", String(repeating: "é", count: 512 * 1024 + 1)] {
        feed.paste(text)
    }
    #expect(rig.log.take("document.send") == nil)
    feed.paste("the whole message")
    #expect(try rig.sent()?["text"] as? String == "the whole message")
}

@MainActor
@Test(.timeLimit(.minutes(1))) func `typed words reach the page while its picture is late, unless a click was held back`() async throws {
    let rig = CanvasRig()
    let feed = rig.store.feed("session")
    let watching = Task { await feed.watch() }
    defer { watching.cancel() }
    let pipe = try await rig.open()
    _ = try await rig.log.next("document.send")
    func late(_ stale: Bool) async throws {
        rig.video[pipe]?.stale(stale)
        try await waitForUpdate { feed.showing == (stale ? .resting : .live) }
    }

    let surface = NSObject()
    feed.show(on: surface, ScreenDisplay())
    try rig.picture(on: pipe)
    try await waitForUpdate { feed.showing == .live }

    try await late(true)
    feed.send(.text("on"))
    #expect(try rig.input()?["text"] as? String == "on")
    feed.paste("pasted")
    #expect(try rig.input()?["text"] as? String == "pasted")
    feed.send(.mouse(.mousePressed, x: 10, y: 10, button: .left))
    feed.send(.text("elsewhere"))
    feed.paste("elsewhere")
    #expect(try rig.sent() == nil)

    try await late(false)
    try await late(true)
    feed.send(.text("again"))
    #expect(try rig.input()?["text"] as? String == "again")
}

@MainActor
@Test(.timeLimit(.minutes(1))) func `an upload finishing after the chooser changes cannot answer the new request`() async throws {
    let rig = CanvasRig()
    let feed = rig.store.feed("session")
    let watching = Task { await feed.watch() }
    defer { watching.cancel() }
    let pipe = try await rig.open()
    _ = try await rig.log.next("document.send")
    func choose(_ id: String) async throws -> BrowserWindow.Chooser {
        rig.video[pipe]?.message(Data(#"""
        {"width":800,"height":600,"shape":"text","pointers":[],"chooser":{"id":"\#(id)","several":false}}
        """#.utf8))
        try await waitForUpdate { feed.window.chooser?.id == id }
        return try #require(feed.window.chooser)
    }

    let first = try await choose("first")
    let file = FileManager.default.temporaryDirectory.appendingPathComponent(UUID().uuidString + ".txt")
    try Data("test".utf8).write(to: file)
    defer { try? FileManager.default.removeItem(at: file) }
    let giving = Task { await feed.give([file], to: first) }
    let attach = try await rig.log.next("canvas.attach")
    let second = try await choose("second")
    try rig.commands.receive(documentEvent("canvas.result", [
        "operation": "canvas.attach", "requestId": #require(attach["requestId"]), "answer": ["key": "saved"],
    ]))
    await giving.value
    await feed.give([], to: first)
    #expect(try rig.sent() == nil)

    await feed.give([], to: second)
    let input = try #require(try rig.input())
    #expect(input["chooser"] as? String == "second" && input["paths"] as? [String] == [])
}
