import QuartzCore
import SwiftUI
#if os(macOS)
    import AppKit

    typealias PlatformView = NSView
    typealias PlatformViewRepresentable = NSViewRepresentable
#else
    import UIKit

    typealias PlatformView = UIView
    typealias PlatformViewRepresentable = UIViewRepresentable
#endif

/// A view that holds layers, on the Mac and the iPhone alike. A press goes through it.
class LayerView: PlatformView {
    /// What the layers are drawn on: the size of the view, the pixels of its screen and the window that it is in.
    struct Surface: Equatable {
        let size: CGSize
        let scale: CGFloat
        let window: ObjectIdentifier?

        var live: Bool { window != nil }
    }

    override required init(frame: CGRect) {
        super.init(frame: frame)
        #if os(macOS)
            wantsLayer = true
        #else
            isUserInteractionEnabled = false
            registerForTraitChanges([UITraitDisplayScale.self]) { (view: LayerView, _: UITraitCollection) in
                view.surfaceChanged()
            }
        #endif
    }

    @available(*, unavailable)
    required init?(coder _: NSCoder) {
        fatalError("init(coder:) is not available")
    }

    final var host: CALayer? { layer }

    final var surface: Surface {
        #if os(macOS)
            let scale = window?.backingScaleFactor ?? NSScreen.main?.backingScaleFactor ?? 2
        #else
            let scale = traitCollection.displayScale > 0 ? traitCollection.displayScale : 2
        #endif
        return Surface(size: bounds.size, scale: scale, window: window.map(ObjectIdentifier.init))
    }

    /// The surface may be another one now.
    func surfaceChanged() {}

    #if os(macOS)
        override var isFlipped: Bool { true }
        override func hitTest(_: NSPoint) -> NSView? { nil }

        override func layout() {
            super.layout()
            surfaceChanged()
        }

        override func viewDidMoveToWindow() {
            super.viewDidMoveToWindow()
            surfaceChanged()
        }

        override func viewDidChangeBackingProperties() {
            super.viewDidChangeBackingProperties()
            surfaceChanged()
        }
    #else
        override func layoutSubviews() {
            super.layoutSubviews()
            surfaceChanged()
        }

        override func didMoveToWindow() {
            super.didMoveToWindow()
            surfaceChanged()
        }
    #endif
}

/// Shows a view that holds layers in SwiftUI.
@MainActor
protocol LayerRepresentable: PlatformViewRepresentable {
    associatedtype Shown: LayerView
    func update(_ view: Shown, _ environment: EnvironmentValues)
}

extension LayerRepresentable {
    #if os(macOS)
        func makeNSView(context _: Context) -> Shown { Shown(frame: .zero) }

        func updateNSView(_ view: Shown, context: Context) {
            update(view, context.environment)
        }
    #else
        func makeUIView(context _: Context) -> Shown { Shown(frame: .zero) }

        func updateUIView(_ view: Shown, context: Context) {
            update(view, context.environment)
        }
    #endif
}
