import KodosiBridge
import SwiftUI
#if os(macOS)
    import AppKit
    import UniformTypeIdentifiers
#endif

private struct WholePicture {
    let name: String
    let image: CGImage
}

struct ChatPictureViewer: View {
    @Environment(\.theme) private var theme
    @Environment(\.displayScale) private var scale
    let chat: SessionChat
    let close: () -> Void
    @State private var current: String
    @State private var held: ViewerPicture?
    @State private var shown = false
    @State private var leaving = false
    @State private var frame = CGRect.zero
    @State private var zoom = PictureZoom()
    @State private var pinch: PictureZoom?
    @State private var pan: CGSize?
    @State private var small: [String: CGImage] = [:]
    @State private var whole: WholePicture?
    @State private var lost: Set<String> = []
    @State private var slide: CGFloat = 0
    @State private var fall = CGSize.zero
    @State private var swiping: Axis?
    #if os(iOS)
        @State private var file: (name: String, url: URL)?
        @FocusState private var focused: Bool
    #else
        @State private var copied = false
        @State private var copyTask: Task<Void, Never>?
    #endif

    private static let space = "chat.picture.viewer"
    private static let gap: CGFloat = 32
    private static let mostStretch: CGFloat = 2
    private static let captionRoom: CGFloat = 76
    private static let fallsAway: CGFloat = 180
    #if os(iOS)
        private static let key: CGFloat = 36
    #else
        private static let key: CGFloat = 30
    #endif

    init(chat: SessionChat, start: String, close: @escaping () -> Void) {
        self.chat = chat
        self.close = close
        _current = State(initialValue: start)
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
            chrome(pictures, index: index, place: place)
                .opacity(shown && fall == .zero ? 1 : 0)
                .animation(theme.motion.fade, value: fall == .zero)
        }
        .frame(maxWidth: .infinity, maxHeight: .infinity)
        .coordinateSpace(.named(Self.space))
        .onGeometryChange(for: CGRect.self) { $0.frame(in: .global) } action: { frame = $0 }
        .simultaneousGesture(pinching)
        .simultaneousGesture(dragging)
        .task(id: current) { await load(around: current) }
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
        .onDisappear { copyTask?.cancel() }
        .turns($copied, to: false, after: .seconds(2))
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
        let image = image(of: entry)
        let place = place(of: entry, several: count > 1)
        let zoom = current ? zoom : PictureZoom()
        let shape = RoundedRectangle(cornerRadius: Radius.md, style: .continuous)
        return ZStack {
            if let image {
                Image(decorative: image, scale: 1).resizable().interpolation(.high).transition(.opacity)
            } else if lost.contains(entry.id) {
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

    private func image(of entry: ViewerPicture) -> CGImage? {
        if let whole, whole.name == entry.id {
            return whole.image
        }
        return chat.keptPicture(entry.picture, small: false) ?? small[entry.id] ?? chat.keptPicture(entry.picture, small: true)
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
            : image(of: entry).map { CGSize(width: $0.width, height: $0.height) }
        guard let shape else {
            let side = min(room.width, room.height) / 2
            return PicturePlace(room: room, fitted: CGSize(width: side, height: side))
        }
        let fit = min(room.width / shape.width, room.height / shape.height, known ? Self.mostStretch / scale : .infinity)
        return PicturePlace(room: room, fitted: CGSize(width: shape.width * fit, height: shape.height * fit))
    }

    private var place: PicturePlace? {
        let pictures = pictures
        return pictures.first { $0.id == current }.map { place(of: $0, several: pictures.count > 1) }
    }

    private func load(around name: String) async {
        let pictures = pictures
        guard let index = pictures.firstIndex(where: { $0.id == name }) else { return }
        let near = pictures[max(0, index - 1) ... min(pictures.count - 1, index + 1)]
        let kept = Set(near.map(\.id))
        small = small.filter { kept.contains($0.key) }
        let entry = pictures[index]
        await loadSmall(entry)
        if whole?.name != name {
            let image = await chat.picture(entry.picture, small: false)
            guard !Task.isCancelled else { return }
            if let image {
                whole = WholePicture(name: name, image: image)
            } else {
                lost.insert(name)
            }
        }
        #if os(iOS)
            if whole?.name == name, let url = try? await chat.pictureFile(entry.picture), !Task.isCancelled {
                file = (name, url)
            }
        #endif
        for entry in near where entry.id != name {
            await loadSmall(entry)
        }
    }

    private func loadSmall(_ entry: ViewerPicture) async {
        guard !Task.isCancelled, small[entry.id] == nil, let image = await chat.picture(entry.picture, small: true), !Task.isCancelled else { return }
        small[entry.id] = image
    }

    private func chrome(_ pictures: [ViewerPicture], index: Int?, place: PicturePlace?) -> some View {
        let several = pictures.count > 1
        let entry = index.map { pictures[$0] }
        return ZStack(alignment: .top) {
            ZStack {
                HStack(spacing: 8) {
                    #if os(iOS)
                        keys { closeKey }
                        Spacer(minLength: 0)
                        keys { shareKey(entry) }
                    #else
                        Spacer(minLength: 0)
                        keys {
                            copyKey
                            saveKey
                        }
                        keys { closeKey }
                    #endif
                }
                if let index, several {
                    counter(index + 1, of: pictures.count)
                }
            }
            .padding(.horizontal, 14).padding(.top, 12)
            if let entry, let place, !entry.caption.isEmpty {
                caption(entry.caption)
                    .padding(.top, place.room.midY + place.fitted.height / 2 + 12)
                    .opacity(zoom.zoomed ? 0 : 1)
                    .animation(theme.motion.fade, value: zoom.zoomed)
            }
            #if os(macOS)
                if let index, several {
                    HStack {
                        keys { stepKey(-1, enabled: index > 0) }
                        Spacer(minLength: 0)
                        keys { stepKey(1, enabled: index < pictures.count - 1) }
                    }
                    .padding(.horizontal, 16)
                    .frame(maxHeight: .infinity)
                }
            #endif
        }
        .frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .top)
    }

    private func keys(@ContentBuilder _ content: () -> some View) -> some View {
        HStack(spacing: 2) { content() }
            .padding(3)
            .raisedCapsule(fill: theme.colors.raised, elevation: .lifted)
    }

    private func counter(_ place: Int, of count: Int) -> some View {
        Text("\(place) of \(count)", bundle: .module)
            .appTextStyle(.footnote).monospacedDigit().foregroundStyle(theme.colors.inkMuted)
        #if os(macOS)
            .padding(.horizontal, 12).frame(height: Self.key + 6)
            .raisedCapsule(fill: theme.colors.raised, elevation: .lifted)
        #else
            .frame(height: Self.key + 6)
        #endif
            .accessibilityHidden(true)
    }

    private func caption(_ text: String) -> some View {
        Text(verbatim: text).appTextStyle(.footnote).foregroundStyle(theme.colors.inkMuted)
            .lineLimit(3).multilineTextAlignment(.center)
        #if os(macOS)
            .padding(.horizontal, 12).padding(.vertical, 8)
            .raised(Radius.md, fill: theme.colors.raised, elevation: .lifted)
        #endif
            .frame(maxWidth: 560)
            .padding(.horizontal, 24)
            .accessibilityHidden(true)
    }

    private var closeKey: some View {
        IconButton(title: "Close", bundle: .module, symbol: .close, identifier: "chat.picture.viewer.close", size: Self.key) {
            dismiss()
        }
        #if os(iOS)
        .keyboardShortcut(.cancelAction)
        #endif
    }

    #if os(iOS)
        @ContentBuilder
        private func shareKey(_ entry: ViewerPicture?) -> some View {
            if let file, let entry, file.name == entry.id, let preview = small[entry.id] ?? image(of: entry) {
                ShareLink(item: file.url, preview: SharePreview(
                    entry.caption.isEmpty ? Text("Picture", bundle: .module) : Text(verbatim: entry.caption),
                    image: Image(decorative: preview, scale: 1),
                )) {
                    IconButtonFace(symbol: .share, size: Self.key)
                }
                .buttonStyle(PressScaleStyle())
                .accessibilityLabel(Text("Share", bundle: .module))
                .accessibilityIdentifier("chat.picture.viewer.share")
            } else {
                IconButton(title: "Share", bundle: .module, symbol: .share, identifier: "chat.picture.viewer.share", size: Self.key) {}
                    .disabled(true)
            }
        }
    #else
        private func stepKey(_ step: Int, enabled: Bool) -> some View {
            IconButton(
                title: step < 0 ? "Previous picture" : "Next picture", bundle: .module, symbol: step < 0 ? .chevronLeft : .chevronRight,
                identifier: step < 0 ? "chat.picture.viewer.previous" : "chat.picture.viewer.next", size: Self.key,
            ) {
                go(step)
            }
            .disabled(!enabled)
        }

        private var copyKey: some View {
            IconButton(
                title: copied ? "Copied" : "Copy picture", bundle: .module, symbol: copied ? .check : .copy,
                identifier: "chat.picture.viewer.copy", size: Self.key, active: copied,
            ) {
                copy()
            }
            .disabled(whole?.name != current)
        }

        private var saveKey: some View {
            IconButton(title: "Save picture…", bundle: .module, symbol: .save, identifier: "chat.picture.viewer.save", size: Self.key) {
                save()
            }
            .disabled(whole?.name != current)
        }
    #endif

    private func go(_ step: Int) {
        let pictures = pictures
        guard step != 0, let index = pictures.firstIndex(where: { $0.id == current }), pictures.indices.contains(index + step) else {
            withAnimation(theme.motion.spring) { slide = 0 }
            return
        }
        pan = nil
        held = pictures[index + step]
        #if os(iOS)
            file = nil
        #else
            copyTask?.cancel()
            copied = false
        #endif
        withAnimation(theme.motion.spring) {
            current = pictures[index + step].id
            slide = 0
            zoom = PictureZoom()
        }
    }

    private func dismiss() {
        guard !leaving else { return }
        leaving = true
        #if os(macOS)
            copyTask?.cancel()
        #endif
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
                    copy()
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

        private func copy() {
            guard let whole, whole.name == current, let entry = pictures.first(where: { $0.id == current }) else { return }
            copyTask?.cancel()
            copyTask = Task {
                let success = await CanvasPicture.copy(whole.image) {
                    try await FileCopy.data(of: chat.pictureFile(entry.picture))
                }
                if !Task.isCancelled { copied = success }
            }
        }

        private func save() {
            guard let entry = pictures.first(where: { $0.id == current }) else { return }
            let panel = NSSavePanel()
            panel.nameFieldStringValue = entry.id
            if let type = UTType(filenameExtension: (entry.id as NSString).pathExtension) {
                panel.allowedContentTypes = [type]
            }
            guard panel.runModal() == .OK, let target = panel.url else { return }
            Task {
                do {
                    try await ChatPictureFile.copy(chat.pictureFile(entry.picture), to: target)
                } catch {
                    NSAlert(error: error).runModal()
                }
            }
        }
    }

    private enum ChatPictureFile {
        @concurrent
        static func copy(_ file: URL, to target: URL) async throws {
            try await FileCopy.data(of: file).write(to: target, options: .atomic)
        }
    }
#endif
