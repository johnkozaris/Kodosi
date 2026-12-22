import CoreGraphics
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

    func watch(_: VideoSize, opened _: Bool) {}

    func resize(to _: VideoSize) {}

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
        watch(size, opened: opened)
        opened = false
    }

    func part() {
        joined = false
        settling?.cancel()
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
        resize(to: size)
    }
}

protocol VideoOutlet: Sendable {
    func show(on surface: Int, _ display: any VideoDisplay)
    func hide()
    func restart()
}

extension VideoChannel: VideoOutlet {}
