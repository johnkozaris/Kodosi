#if os(macOS)
    import AppKit
    import CoreGraphics
    import Foundation
    import ImageIO
    import SwiftUI
    import UniformTypeIdentifiers

    actor CanvasPicture {
        static let decoder = CanvasPicture()
        static let maxPixelSide = 4096
        private static let rasterTypes: Set<UTType> = [.png, .jpeg, .gif, .webP, .bmp]

        func decode(_ data: Data) -> CGImage? {
            guard !Task.isCancelled, !data.isEmpty,
                  let source = CGImageSourceCreateWithData(data as CFData, [kCGImageSourceShouldCache: false] as CFDictionary),
                  CGImageSourceGetCount(source) == 1,
                  let identifier = CGImageSourceGetType(source) as String?,
                  let type = UTType(identifier), Self.rasterTypes.contains(type),
                  let properties = CGImageSourceCopyPropertiesAtIndex(source, 0, nil) as? [CFString: Any],
                  let width = properties[kCGImagePropertyPixelWidth] as? Int,
                  let height = properties[kCGImagePropertyPixelHeight] as? Int,
                  width > 0, height > 0, width <= 64 * 1024 * 1024 / height
            else { return nil }
            let side = min(max(width, height), Self.maxPixelSide)
            return CGImageSourceCreateThumbnailAtIndex(source, 0, [
                kCGImageSourceCreateThumbnailFromImageAlways: true,
                kCGImageSourceThumbnailMaxPixelSize: side,
                kCGImageSourceCreateThumbnailWithTransform: true,
                kCGImageSourceShouldCacheImmediately: true,
            ] as CFDictionary)
        }

        @MainActor
        static func copy(_ image: CGImage, data: () async throws -> Data) async -> Bool {
            let board = NSPasteboard.general
            let change = board.changeCount
            guard let data = try? await data(), !Task.isCancelled else { return false }
            let items = await pasteboardItems(data: data, image: image)
            guard !Task.isCancelled, !items.isEmpty, board.changeCount == change else { return false }
            let item = NSPasteboardItem()
            for (type, payload) in items {
                guard item.setData(payload, forType: NSPasteboard.PasteboardType(type)) else { return false }
            }
            board.clearContents()
            return board.writeObjects([item])
        }

        @concurrent
        static func pasteboardItems(data: Data, image: CGImage) async -> [(type: String, data: Data)] {
            var items: [(type: String, data: Data)] = []
            if let source = CGImageSourceCreateWithData(data as CFData, nil), let type = CGImageSourceGetType(source) as String? {
                items.append((type, data))
                if type == UTType.png.identifier {
                    return items
                }
            }
            let png = NSMutableData()
            if let destination = CGImageDestinationCreateWithData(png, UTType.png.identifier as CFString, 1, nil) {
                CGImageDestinationAddImage(destination, image, nil)
                if CGImageDestinationFinalize(destination) {
                    items.append((UTType.png.identifier, png as Data))
                }
            }
            return items
        }
    }

    struct CanvasPictureView: NSViewRepresentable {
        @Environment(\.theme) private var theme
        let image: CGImage
        let data: Data
        let name: String

        func makeNSView(context _: Context) -> CanvasPictureScrollView {
            let view = CanvasPictureScrollView()
            view.reduceMotion = theme.motion.reduced
            view.update(image: image, data: data, name: name)
            return view
        }

        func updateNSView(_ view: CanvasPictureScrollView, context _: Context) {
            view.reduceMotion = theme.motion.reduced
            view.update(image: image, data: data, name: name)
        }

        static func dismantleNSView(_ view: CanvasPictureScrollView, coordinator _: ()) {
            view.releaseContent()
        }
    }

    @MainActor
    final class CanvasPictureScrollView: NSScrollView, NSUserInterfaceValidations {
        private static let minZoom: CGFloat = 1
        private static let maxZoom: CGFloat = 8
        private static let doubleZoom: CGFloat = 2.5
        private static let keyZoomStep: CGFloat = 1.25
        private static let keyPanStep: CGFloat = 48

        private let pictureView = CanvasPictureDocumentView()
        private var currentImage: CGImage?
        private var rawData = Data()
        var reduceMotion = false
        private var drag: (window: NSPoint, clip: NSPoint)?
        private var pendingFit = false
        private var copyTask: Task<Void, Never>?

        private var zoomed: Bool {
            magnification > Self.minZoom + 0.01
        }

        /// The picture's view fills the viewport, and the zoom does the rest.
        private var fits: Bool {
            bounds.width <= 0 || bounds.height <= 0
                || abs(pictureView.frame.width - bounds.width) <= 0.5 && abs(pictureView.frame.height - bounds.height) <= 0.5
        }

        override init(frame frameRect: NSRect) {
            super.init(frame: frameRect)
            drawsBackground = false
            borderType = .noBorder
            hasVerticalScroller = true
            hasHorizontalScroller = true
            autohidesScrollers = true
            scrollerStyle = .overlay
            allowsMagnification = true
            minMagnification = Self.minZoom
            maxMagnification = Self.maxZoom
            documentView = pictureView
        }

        @available(*, unavailable)
        required init?(coder _: NSCoder) {
            fatalError("init(coder:) is not available")
        }

        override var acceptsFirstResponder: Bool {
            true
        }

        func update(image: CGImage, data: Data, name: String) {
            let imageChanged = currentImage !== image
            currentImage = image
            rawData = data
            if imageChanged {
                copyTask?.cancel()
                pictureView.setImage(image, name: name)
            } else {
                pictureView.setName(name)
            }
            fitSoon()
        }

        func releaseContent() {
            copyTask?.cancel()
            copyTask = nil
            currentImage = nil
            rawData = Data()
            pictureView.clearImage()
        }

        override func layout() {
            super.layout()
            fitSoon()
        }

        private func fitSoon() {
            guard !pendingFit, !fits else { return }
            pendingFit = true
            DispatchQueue.main.async { [weak self] in
                guard let self else { return }
                pendingFit = false
                guard !fits else { return }
                pictureView.frame = NSRect(origin: .zero, size: bounds.size)
                show(from: zoomed ? contentView.bounds.origin : .zero)
            }
        }

        private func show(from origin: NSPoint) {
            contentView.scroll(to: contentView.constrainBoundsRect(NSRect(origin: origin, size: contentView.bounds.size)).origin)
            reflectScrolledClipView(contentView)
        }

        override func viewDidChangeBackingProperties() {
            super.viewDidChangeBackingProperties()
            pictureView.setScale(window?.backingScaleFactor ?? 2)
        }

        override func viewDidMoveToWindow() {
            super.viewDidMoveToWindow()
            pictureView.setScale(window?.backingScaleFactor ?? 2)
        }

        func setZoom(_ target: CGFloat, centeredAt documentPoint: NSPoint? = nil, animated: Bool = false) {
            let clamped = min(max(target, Self.minZoom), Self.maxZoom)
            let center = documentPoint ?? NSPoint(x: documentVisibleRect.midX, y: documentVisibleRect.midY)
            if animated, !reduceMotion {
                animator().setMagnification(clamped, centeredAt: center)
            } else {
                setMagnification(clamped, centeredAt: center)
            }
            if clamped <= Self.minZoom + 0.001 { show(from: .zero) }
            window?.invalidateCursorRects(for: self)
        }

        private func toggleZoom(at event: NSEvent) {
            setZoom(zoomed ? Self.minZoom : Self.doubleZoom, centeredAt: pictureView.convert(event.locationInWindow, from: nil), animated: true)
        }

        override func resetCursorRects() {
            if zoomed {
                addCursorRect(bounds, cursor: drag != nil ? .closedHand : .openHand)
            } else {
                super.resetCursorRects()
            }
        }

        override func mouseDown(with event: NSEvent) {
            window?.makeFirstResponder(pictureView)
            if event.clickCount == 2 {
                toggleZoom(at: event)
            } else if zoomed {
                drag = (event.locationInWindow, contentView.bounds.origin)
                window?.invalidateCursorRects(for: self)
            }
        }

        override func mouseDragged(with event: NSEvent) {
            guard let drag, zoomed else {
                super.mouseDragged(with: event)
                return
            }
            show(from: NSPoint(x: drag.clip.x - (event.locationInWindow.x - drag.window.x) / magnification,
                               y: drag.clip.y - (event.locationInWindow.y - drag.window.y) / magnification))
        }

        override func mouseUp(with event: NSEvent) {
            if drag != nil {
                drag = nil
                window?.invalidateCursorRects(for: self)
                return
            }
            super.mouseUp(with: event)
        }

        override func smartMagnify(with event: NSEvent) {
            toggleZoom(at: event)
        }

        override func magnify(with event: NSEvent) {
            super.magnify(with: event)
            window?.invalidateCursorRects(for: self)
        }

        override func scrollWheel(with event: NSEvent) {
            if !event.modifierFlags.isDisjoint(with: [.command, .option]) {
                let lines: CGFloat = event.hasPreciseScrollingDeltas ? 1 : 10
                let factor = exp(event.scrollingDeltaY * lines * 0.01)
                let point = pictureView.convert(event.locationInWindow, from: nil)
                setZoom(magnification * factor, centeredAt: point, animated: false)
                return
            }
            super.scrollWheel(with: event)
        }

        override func performKeyEquivalent(with event: NSEvent) -> Bool {
            guard window?.firstResponder === self || window?.firstResponder === pictureView else {
                return super.performKeyEquivalent(with: event)
            }
            if handleCommandKey(event) {
                return true
            }
            return super.performKeyEquivalent(with: event)
        }

        override func keyDown(with event: NSEvent) {
            if handleCommandKey(event) {
                return
            }
            let modifiers = event.modifierFlags.intersection([.command, .control, .option, .shift])
            if modifiers.isEmpty, zoomed {
                let step = Self.keyPanStep / magnification
                var origin = contentView.bounds.origin
                switch event.keyCode {
                case 123: origin.x -= step
                case 124: origin.x += step
                case 125: origin.y -= step
                case 126: origin.y += step
                default:
                    super.keyDown(with: event)
                    return
                }
                show(from: origin)
                return
            }
            super.keyDown(with: event)
        }

        private func handleCommandKey(_ event: NSEvent) -> Bool {
            let modifiers = event.modifierFlags.intersection([.command, .control, .option, .shift])
            let key = event.charactersIgnoringModifiers?.lowercased() ?? ""
            guard modifiers == .command || modifiers == [.command, .shift] else { return false }
            switch key {
            case "+", "=":
                setZoom(magnification * Self.keyZoomStep, animated: true)
                return true
            case "-":
                setZoom(magnification / Self.keyZoomStep, animated: true)
                return true
            case "0":
                setZoom(Self.minZoom, animated: true)
                return true
            case "c" where modifiers == .command:
                copyImage()
                return true
            default:
                return false
            }
        }

        func validateUserInterfaceItem(_ item: any NSValidatedUserInterfaceItem) -> Bool {
            if item.action == #selector(copy(_:)) {
                return currentImage != nil
            }
            return true
        }

        @objc func copy(_: Any?) {
            copyImage()
        }

        func copyImage() {
            guard let image = currentImage else { return }
            let data = rawData
            copyTask?.cancel()
            copyTask = Task { _ = await CanvasPicture.copy(image) { data } }
        }

        override func menu(for _: NSEvent) -> NSMenu? {
            let menu = NSMenu()
            menu.autoenablesItems = false
            let item = NSMenuItem(title: String(localized: "Copy", bundle: .module), action: #selector(copy(_:)), keyEquivalent: "")
            item.image = NSImage(symbolName: KodosiIcon.copy.name, bundle: .module, variableValue: 1)
            item.target = self
            item.isEnabled = currentImage != nil
            menu.addItem(item)
            return menu
        }
    }

    @MainActor
    private final class CanvasPictureDocumentView: NSView {
        private let imageLayer = CALayer()

        override var acceptsFirstResponder: Bool {
            true
        }

        override init(frame frameRect: NSRect) {
            super.init(frame: frameRect)
            wantsLayer = true
            imageLayer.contentsGravity = .resizeAspect
            imageLayer.minificationFilter = .trilinear
            imageLayer.magnificationFilter = .linear
            layer?.addSublayer(imageLayer)
            setAccessibilityElement(true)
            setAccessibilityRole(.image)
            setAccessibilityIdentifier("canvas.picture")
        }

        @available(*, unavailable)
        required init?(coder _: NSCoder) {
            fatalError("init(coder:) is not available")
        }

        private func atOnce(_ change: () -> Void) {
            CATransaction.begin()
            CATransaction.setDisableActions(true)
            change()
            CATransaction.commit()
        }

        func setImage(_ image: CGImage, name: String) {
            atOnce { imageLayer.contents = image }
            setName(name)
        }

        func setName(_ name: String) {
            setAccessibilityLabel(name)
        }

        func clearImage() {
            atOnce { imageLayer.contents = nil }
        }

        func setScale(_ scale: CGFloat) {
            atOnce { imageLayer.contentsScale = max(scale, 1) }
        }

        override func layout() {
            super.layout()
            atOnce { imageLayer.frame = bounds }
        }

        override func menu(for event: NSEvent) -> NSMenu? {
            enclosingScrollView?.menu(for: event)
        }
    }
#endif
