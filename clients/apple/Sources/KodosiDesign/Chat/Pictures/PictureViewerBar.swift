import KodosiBridge
import SwiftUI

/// What stands over a picture in the viewer: its words, its place among the others, and the keys.
struct PictureViewerBar: View {
    @Environment(\.theme) private var theme
    @Bindable var viewed: ViewedPictures
    let pictures: [ViewerPicture]
    let index: Int?
    let place: PicturePlace?
    let zoomed: Bool
    let go: (Int) -> Void
    let close: () -> Void

    #if os(iOS)
        private static let key: CGFloat = 36
    #else
        private static let key: CGFloat = 30
    #endif

    private var entry: ViewerPicture? {
        index.map { pictures[$0] }
    }

    private var several: Bool {
        pictures.count > 1
    }

    var body: some View {
        ZStack(alignment: .top) {
            ZStack {
                HStack(spacing: 8) {
                    #if os(iOS)
                        keys { closeKey }
                        Spacer(minLength: 0)
                        keys { shareKey }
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
                    counter(index + 1)
                }
            }
            .padding(.horizontal, 14).padding(.top, 12)
            if let entry, let place, !entry.caption.isEmpty {
                caption(entry.caption)
                    .padding(.top, place.room.midY + place.fitted.height / 2 + 12)
                    .opacity(zoomed ? 0 : 1)
                    .animation(theme.motion.fade, value: zoomed)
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
        #if os(macOS)
            .turns($viewed.copied, to: nil, after: .seconds(2))
        #endif
    }

    private func keys(@ContentBuilder _ content: () -> some View) -> some View {
        HStack(spacing: 2) { content() }
            .padding(3)
            .raisedCapsule(fill: theme.colors.raised, elevation: .lifted)
    }

    private func counter(_ number: Int) -> some View {
        Text("\(number) of \(pictures.count)", bundle: .module)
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
        IconButton(title: "Close", bundle: .module, symbol: .close, identifier: "chat.picture.viewer.close", size: Self.key, action: close)
        #if os(iOS)
            .keyboardShortcut(.cancelAction)
        #endif
    }

    #if os(iOS)
        @ContentBuilder
        private var shareKey: some View {
            if let entry, let (file, preview) = viewed.shared(entry) {
                ShareLink(item: file, preview: SharePreview(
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
            let copied = entry != nil && viewed.copied == entry?.id
            return IconButton(
                title: copied ? "Copied" : "Copy picture", bundle: .module, symbol: copied ? .check : .copy,
                identifier: "chat.picture.viewer.copy", size: Self.key, active: copied,
            ) {
                if let entry { viewed.copy(entry) }
            }
            .disabled(!isWhole)
        }

        private var saveKey: some View {
            IconButton(title: "Save picture…", bundle: .module, symbol: .save, identifier: "chat.picture.viewer.save", size: Self.key) {
                if let entry { viewed.save(entry) }
            }
            .disabled(!isWhole)
        }

        private var isWhole: Bool {
            entry.map(viewed.canCopy) ?? false
        }
    #endif
}
