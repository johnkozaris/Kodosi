import KodosiBridge
import SwiftUI
#if os(macOS)
    import AppKit
#endif

/// The pictures of a chat, one at a time over everything else.
struct ChatPictureViewer: View {
    @Environment(\.theme) private var theme
    @Environment(\.displayScale) private var scale
    let chat: SessionChat
    let close: () -> Void
    @State private var current: String
    @State private var held: ViewerPicture?
    @State private var viewed: ViewedPictures
    @State private var shown = false
    @State private var leaving = false
    @State private var frame = CGRect.zero
    @State private var zoom = PictureZoom()
    @State private var pinch: PictureZoom?
    @State private var pan: CGSize?
    @State private var slide: CGFloat = 0
    @State private var fall = CGSize.zero
    @State private var swiping: Axis?
    #if os(iOS)
        @FocusState private var focused: Bool
    #endif

    private static let space = "chat.picture.viewer"
    private static let gap: CGFloat = 32
    private static let mostStretch: CGFloat = 2
    private static let captionRoom: CGFloat = 76
    private static let fallsAway: CGFloat = 180

    init(chat: SessionChat, start: String, close: @escaping () -> Void) {
        self.chat = chat
        self.close = close
        _current = State(initialValue: start)
        _viewed = State(initialValue: ViewedPictures(of: chat))
    }

    var body: some View {
        let pictures = pictures
        let index = pictures.firstIndex { $0.id == current }
        let place = index.map { place(of: pictures[$0], several: pictures.count > 1) }
        ZStack {
            backdrop
            if let index {
                pages(pictures, index: index)
            }
            PictureViewerBar(viewed: viewed, pictures: pictures, index: index, place: place, zoomed: zoom.zoomed, go: go, close: dismiss)
                .opacity(shown && fall == .zero ? 1 : 0)
                .animation(theme.motion.fade, value: fall == .zero)
        }
        .frame(maxWidth: .infinity, maxHeight: .infinity)
        .coordinateSpace(.named(Self.space))
        .onGeometryChange(for: CGRect.self) { $0.frame(in: .global) } action: { frame = $0 }
        .simultaneousGesture(pinching)
        .simultaneousGesture(dragging)
        .task(id: current) { await viewed.load(pictures, around: current) }
        .onAppear {
            held = pictures.first { $0.id == current }
            withAnimation(theme.motion.spring) { shown = true }
            #if os(iOS)
                focused = true
            #endif
        }
        #if os(macOS)
        .background {
            OverlayInput(layer: .picture, enabled: !leaving) { event in
                !(event.window?.firstResponder is NSText) && hear(event)
            }
        }
        #else
        .focusable()
        .focused($focused)
        .focusEffectDisabled()
        .onKeyPress(.leftArrow) {
            go(-1)
            return .handled
        }
        .onKeyPress(.rightArrow) {
            go(1)
            return .handled
        }
        #endif
        .accessibilityElement(children: .contain)
        .accessibilityAddTraits(.isModal)
        .accessibilityAction(.escape) { dismiss() }
        .accessibilityIdentifier("chat.picture.viewer")
    }

    private var pictures: [ViewerPicture] {
        let listed = chat.viewerPictures
        return listed.contains { $0.id == current } ? listed : held.map { [$0] } ?? []
    }

    private var falling: CGFloat {
        min(1, max(0, fall.height) / max(frame.height * 0.5, 1))
    }

    private var backdrop: some View {
        Rectangle()
            .fill(backdropFill)
            .opacity(shown ? 1 - falling : 0)
            .ignoresSafeArea()
            .contentShape(Rectangle())
        #if os(macOS)
            .onTapGesture { dismiss() }
        #endif
            .accessibilityHidden(true)
    }

    private var backdropFill: Color {
        #if os(iOS)
            theme.colors.ground
        #else
            theme.dim
        #endif
    }

    private func pages(_ pictures: [ViewerPicture], index: Int) -> some View {
        let near = Array(pictures.enumerated())[max(0, index - 1) ... min(pictures.count - 1, index + 1)]
        let pitch = frame.width + Self.gap
        return ZStack {
            ForEach(near, id: \.element.id) { offset, entry in
                page(entry, current: offset == index, place: offset + 1, of: pictures.count)
                    .offset(x: CGFloat(offset - index) * pitch + slide)
            }
        }
        .offset(fall)
        .scaleEffect((shown ? 1 : 0.95) * (1 - falling * 0.2))
        .offset(y: shown || fall != .zero ? 0 : 18)
        .opacity(shown ? 1 : 0)
    }

    private func page(_ entry: ViewerPicture, current: Bool, place index: Int, of count: Int) -> some View {
        let image = viewed.image(of: entry)
        let place = place(of: entry, several: count > 1)
        let zoom = current ? zoom : PictureZoom()
        let shape = RoundedRectangle(cornerRadius: Radius.md, style: .continuous)
        return ZStack {
            if let image {
                Image(decorative: image, scale: 1).resizable().interpolation(.high).transition(.opacity)
            } else if viewed.lost.contains(entry.id) {
                ChatPictureSign(side: min(place.fitted.width, place.fitted.height)).transition(.opacity)
            }
        }
        .frame(width: place.fitted.width * zoom.scale, height: place.fitted.height * zoom.scale)
        .clipShape(shape)
        .background { RaisedBackground(shape: shape, fill: theme.colors.surface, elevation: .floating) }
        .animation(theme.motion.fade, value: image != nil)
        .contentShape(shape)
        .onTapGesture(count: 2, coordinateSpace: .named(Self.space)) { point in
            withAnimation(theme.motion.spring) { self.zoom.toggle(at: point, in: self.place) }
        }
        #if os(macOS)
        .pointerStyle(zoom.zoomed ? (pan == nil ? .grabIdle : .grabActive) : nil)
        #endif
        .offset(zoom.offset)
        .position(x: place.room.midX, y: place.room.midY)
        .accessibilityElement()
        .accessibilityLabel(entry.caption.isEmpty ? Text("Picture", bundle: .module) : Text(verbatim: entry.caption))
        .accessibilityValue(count > 1 ? Text("\(index) of \(count)", bundle: .module) : Text(verbatim: ""))
        .accessibilityAddTraits(.isImage)
        .accessibilityAdjustableAction { direction in
            switch direction {
            case .increment: go(1)
            case .decrement: go(-1)
            @unknown default: break
            }
        }
        .accessibilityHidden(!current)
    }

    private func place(of entry: ViewerPicture, several: Bool) -> PicturePlace {
        #if os(iOS)
            var insets = EdgeInsets(top: 56, leading: 8, bottom: 16, trailing: 8)
        #else
            var insets = EdgeInsets(top: 60, leading: several ? 76 : 28, bottom: 28, trailing: several ? 76 : 28)
        #endif
        if !entry.caption.isEmpty {
            insets.bottom += Self.captionRoom
        }
        let room = CGRect(x: insets.leading, y: insets.top, width: max(frame.width - insets.leading - insets.trailing, 1),
                          height: max(frame.height - insets.top - insets.bottom, 1))
        let picture = entry.picture
        let known = picture.width > 0 && picture.height > 0
        let shape = known ? CGSize(width: picture.width, height: picture.height)
            : viewed.image(of: entry).map { CGSize(width: $0.width, height: $0.height) }
        guard let shape else {
            let side = min(room.width, room.height) / 2
            return PicturePlace(room: room, fitted: CGSize(width: side, height: side))
        }
        let fit = min(room.width / shape.width, room.height / shape.height, known ? Self.mostStretch / scale : .infinity)
        return PicturePlace(room: room, fitted: CGSize(width: shape.width * fit, height: shape.height * fit),
                            natural: 1 / (fit * scale))
    }

    private var place: PicturePlace? {
        let pictures = pictures
        return pictures.first { $0.id == current }.map { place(of: $0, several: pictures.count > 1) }
    }

    private func go(_ step: Int) {
        let pictures = pictures
        guard step != 0, let index = pictures.firstIndex(where: { $0.id == current }), pictures.indices.contains(index + step) else {
            withAnimation(theme.motion.spring) { slide = 0 }
            return
        }
        pan = nil
        held = pictures[index + step]
        withAnimation(theme.motion.spring) {
            current = pictures[index + step].id
            slide = 0
            zoom = PictureZoom()
        }
    }

    private func dismiss() {
        guard !leaving else { return }
        leaving = true
        guard let fade = theme.motion.fade else {
            close()
            return
        }
        withAnimation(fade) {
            shown = false
            if fall != .zero {
                fall.height = frame.height
            }
        } completion: {
            close()
        }
    }

    private var pinching: some Gesture {
        MagnifyGesture(minimumScaleDelta: 0.01)
            .onChanged { value in
                guard let place else { return }
                if pinch == nil {
                    pinch = zoom
                    pan = nil
                    withAnimation(theme.motion.spring) {
                        slide = 0
                        fall = .zero
                    }
                }
                zoom = (pinch ?? zoom).pinched(by: value.magnification, at: value.startLocation, in: place)
            }
            .onEnded { _ in
                pinch = nil
                withAnimation(theme.motion.spring) { zoom.settle(in: place) }
            }
    }

    private var dragging: some Gesture {
        DragGesture(minimumDistance: 6, coordinateSpace: .named(Self.space))
            .onChanged { value in
                guard pinch == nil else { return }
                if zoom.zoomed || pan != nil {
                    move(by: value.translation)
                } else {
                    #if os(iOS)
                        swipe(value.translation)
                    #endif
                }
            }
            .onEnded { value in
                defer { swiping = nil }
                if let base = pan {
                    pan = nil
                    withAnimation(theme.motion.spring) { if let place { zoom.move(from: base, by: value.predictedEndTranslation, in: place) } }
                    return
                }
                guard pinch == nil else { return }
                switch swiping {
                case .horizontal:
                    let reach = value.predictedEndTranslation.width
                    go(reach < -frame.width / 3 ? 1 : reach > frame.width / 3 ? -1 : 0)
                case .vertical:
                    if value.translation.height > 0, value.predictedEndTranslation.height > Self.fallsAway {
                        dismiss()
                    } else {
                        withAnimation(theme.motion.spring) { fall = .zero }
                    }
                case nil:
                    break
                }
            }
    }

    #if os(iOS)
        private func swipe(_ translation: CGSize) {
            if swiping == nil {
                swiping = abs(translation.width) > abs(translation.height) ? .horizontal : .vertical
            }
            if swiping == .horizontal {
                let pictures = pictures
                let edge = translation.width > 0 ? pictures.first : pictures.last
                slide = edge?.id == current ? translation.width.stretched(in: frame.width) : translation.width
            } else {
                fall = CGSize(width: translation.width,
                              height: translation.height > 0 ? translation.height : translation.height.stretched(in: frame.height))
            }
        }
    #endif

    private func move(by way: CGSize) {
        guard let place else { return }
        let base = pan ?? CGSize(width: zoom.offset.width - way.width, height: zoom.offset.height - way.height)
        pan = base
        zoom.move(from: base, by: way, in: place, stretches: true)
    }
}

#if os(macOS)
    extension ChatPictureViewer {
        private static let keyOfC: UInt16 = 8

        private func hear(_ event: NSEvent) -> Bool {
            switch event.type {
            case .keyDown:
                let modifiers = event.modifierFlags.intersection([.command, .control, .option, .shift])
                let key = event.charactersIgnoringModifiers?.lowercased() ?? ""
                switch event.keyCode {
                case 53: dismiss()
                case 123 where modifiers.isEmpty: go(-1)
                case 124 where modifiers.isEmpty: go(1)
                default:
                    guard modifiers == .command, key == "c" || event.keyCode == Self.keyOfC && !key.allSatisfy(\.isASCII) else { return false }
                    if let entry = pictures.first(where: { $0.id == current }) { viewed.copy(entry) }
                }
                return true
            case .scrollWheel:
                scroll(event)
                return true
            case .smartMagnify:
                withAnimation(theme.motion.spring) { zoom.toggle(at: point(of: event), in: place) }
                return true
            default:
                return false
            }
        }

        private func scroll(_ event: NSEvent) {
            let lines: CGFloat = event.hasPreciseScrollingDeltas ? 1 : 10
            let delta = CGSize(width: event.scrollingDeltaX * lines, height: event.scrollingDeltaY * lines)
            guard let place else { return }
            if !event.modifierFlags.isDisjoint(with: [.command, .option]) {
                zoom.zoom(to: zoom.scale * exp(delta.height * 0.01), at: point(of: event), in: place)
            } else if zoom.zoomed {
                zoom.move(from: zoom.offset, by: delta, in: place)
            }
        }

        private func point(of event: NSEvent) -> CGPoint {
            guard let view = event.window?.contentView else { return CGPoint(x: frame.width / 2, y: frame.height / 2) }
            let local = view.convert(event.locationInWindow, from: nil)
            let top = view.isFlipped ? local.y : view.bounds.height - local.y
            return CGPoint(x: local.x - frame.minX, y: top - frame.minY)
        }
    }
#endif
