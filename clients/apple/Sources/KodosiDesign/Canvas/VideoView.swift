import KodosiBridge
import QuartzCore
import SwiftUI

@MainActor
struct VideoView {
    let feed: VideoFeed
    var placement: VideoPlacement?
    var resting = false

    private func update(_ view: VideoSurface) {
        view.show(feed)
        view.player.place(placement)
        view.player.rest(resting)
    }
}

#if os(macOS)
    extension VideoView: NSViewRepresentable {
        func makeNSView(context _: Context) -> VideoSurface {
            VideoSurface(feed: feed)
        }

        func updateNSView(_ view: VideoSurface, context _: Context) {
            update(view)
        }

        static func dismantleNSView(_ view: VideoSurface, coordinator _: ()) {
            view.leave()
        }
    }

    final class VideoSurface: NSView {
        fileprivate let player = VideoPlayer(layer: CAMetalLayer())
        fileprivate weak var feed: VideoFeed?

        init(feed: VideoFeed) {
            super.init(frame: .zero)
            layer = player.layer
            wantsLayer = true
            show(feed)
            player.seed(feed.still)
        }

        @available(*, unavailable)
        required init?(coder _: NSCoder) {
            nil
        }

        override func layout() {
            super.layout()
            fit()
        }

        override func viewDidChangeBackingProperties() {
            super.viewDidChangeBackingProperties()
            fit()
        }

        private func fit() {
            player.resize(to: bounds.size, scale: window?.backingScaleFactor ?? 1)
        }
    }

#else
    extension VideoView: UIViewRepresentable {
        func makeUIView(context _: Context) -> VideoSurface {
            VideoSurface(feed: feed)
        }

        func updateUIView(_ view: VideoSurface, context _: Context) {
            update(view)
        }

        static func dismantleUIView(_ view: VideoSurface, coordinator _: ()) {
            view.leave()
        }
    }

    final class VideoSurface: UIView {
        override static var layerClass: AnyClass {
            CAMetalLayer.self
        }

        // swiftlint:disable:next force_cast
        fileprivate lazy var player = VideoPlayer(layer: layer as! CAMetalLayer)
        fileprivate weak var feed: VideoFeed?

        init(feed: VideoFeed) {
            super.init(frame: .zero)
            show(feed)
            player.seed(feed.still)
        }

        @available(*, unavailable)
        required init?(coder _: NSCoder) {
            nil
        }

        override func layoutSubviews() {
            super.layoutSubviews()
            player.resize(to: bounds.size, scale: traitCollection.displayScale)
        }
    }
#endif

private extension VideoSurface {
    func show(_ feed: VideoFeed) {
        self.feed = feed
        feed.show(on: self, player)
    }

    func leave() {
        if feed?.hide(from: self) == true, let still = player.still() {
            feed?.still = still
        }
    }
}
