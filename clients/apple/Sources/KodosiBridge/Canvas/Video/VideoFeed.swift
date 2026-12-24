import CoreGraphics
import Foundation
import Observation

/// What the streams of the browser and of a screen share: the view that shows the pictures, what that view has now, and
/// the size that the view asks for.
@MainActor
@Observable
public class VideoFeed {
    private static let settle = Duration.milliseconds(250)

    public internal(set) var picture = VideoPicture.waiting {
        didSet {
            if picture != oldValue { pictureChanged() }
        }
    }

    public internal(set) var failure: String?
    public internal(set) var offline = false
    public var still: VideoStill?
    @ObservationIgnored public var viewSize = CGSize.zero {
        didSet {
            if viewSize != oldValue {
                viewResized()
                settleSize()
            }
        }
    }

    @ObservationIgnored public var viewScale: CGFloat = 1 {
        didSet {
            if viewScale != oldValue {
                settleSize()
            }
        }
    }

    @ObservationIgnored weak var store: CanvasStore?
    @ObservationIgnored let session: String
    @ObservationIgnored var joined = false
    @ObservationIgnored var opened = false
    @ObservationIgnored private let outlet: any VideoOutlet
    @ObservationIgnored private weak var surface: AnyObject?
    @ObservationIgnored private var surfaces = 0
    @ObservationIgnored private var sentSize: VideoSize?
    @ObservationIgnored private var settling: Task<Void, Never>?

    init(store: CanvasStore, session: String, outlet: any VideoOutlet) {
        self.store = store
        self.session = session
        self.outlet = outlet
    }

    /// The picture of the last view is good for the next one.
    var keepsPicture: Bool { false }

    var takesSize: Bool { true }

    func pictureChanged() {}

    func viewResized() {}

    /// Shows the stream until the task ends. `copied` gets what a person copied in it.
    public func watch(copied _: (String) -> Void = { _ in }) async {}

    /// What else the computer has to know before it sends pictures.
    var wishes: [String: JSONValue] { [:] }

    func settled() {
        sendSize()
    }

    public func show(on surface: AnyObject, _ display: any VideoDisplay) {
        let fresh = surface !== self.surface
        if fresh {
            self.surface = surface
            surfaces += 1
            if !keepsPicture {
                picture = .waiting
            }
        }
        outlet.show(on: surfaces, display)
        if fresh {
            outlet.restart()
        }
    }

    @discardableResult
    public func hide(from surface: AnyObject) -> Bool {
        guard surface === self.surface else { return false }
        self.surface = nil
        outlet.hide()
        return true
    }

    func forgetView() {
        outlet.hide()
        surface = nil
        still = nil
        picture = .waiting
    }

    /// The channel tells which view it drew on, and an answer for an earlier one comes too late.
    func drew(on number: Int) -> Bool {
        guard number == surfaces, surface != nil else { return false }
        picture = .live
        still = nil
        return true
    }

    func keepPicture() {
        if picture == .live {
            picture = .kept
        }
    }

    public func open() {
        opened = true
        if joined {
            join()
        }
    }

    func join() {
        failure = nil
        joined = true
        let size = currentSize
        sentSize = size
        let watch: [String: JSONValue] = [
            "type": "watch", "size": size.json, "decoders": DeviceDecoder.json, "anchors": true, "opened": .bool(opened),
        ]
        outlet.post(.object(watch.merging(wishes) { $1 }), motion: false)
        opened = false
    }

    func part() {
        joined = false
        settling?.cancel()
    }

    /// Opens the link and takes what it says, until it closes or the person watches something else.
    func follow<Message>(_ link: DocumentLink, _ heard: AsyncStream<VideoChannel<Message>.Heard>, while current: () -> Bool = { true },
                         take: (VideoChannel<Message>.Heard) -> Void) async
    {
        failure = nil
        do {
            try await link.open()
        } catch {
            if !Task.isCancelled, current() { failure = error.localizedDescription }
            return
        }
        for await item in heard {
            guard !Task.isCancelled, current() else { return }
            switch item {
            case .news(.open): join()
            case .news(.closed): return
            default: take(item)
            }
        }
    }

    private var currentSize: VideoSize {
        VideoSize(viewSize, scale: viewScale, hot: store?.hot ?? false)
    }

    private func settleSize() {
        settling?.cancel()
        settling = Task { [weak self] in
            try? await Task.sleep(for: Self.settle)
            guard !Task.isCancelled else { return }
            self?.settled()
        }
    }

    func sendSize() {
        let size = currentSize
        guard joined, takesSize, size != sentSize else { return }
        sentSize = size
        outlet.post(["type": "size", "size": size.json], motion: false)
    }
}

protocol VideoOutlet: Sendable {
    func show(on surface: Int, _ display: any VideoDisplay)
    func hide()
    func restart()
    func post(_ message: JSONValue, motion: Bool)
}

extension VideoChannel: VideoOutlet {}
