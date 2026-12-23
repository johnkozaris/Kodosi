import KodosiBridge
import SwiftUI

/// The tabs of the shared browser, and the key for one more.
struct BrowserTabs: View {
    @Environment(\.theme) private var theme
    @Environment(\.horizontalSizeClass) private var width
    @Environment(\.onScreen) private var onScreen
    @Namespace private var thumb
    #if os(macOS)
        @State private var pointed: String?
    #endif
    let feed: BrowserFeed
    let tabs: [BrowserWindow.Tab]
    /// Asks the person for the address of the tab that they opened.
    let named: () -> Void

    var body: some View {
        let active = tabs.first(where: \.active)?.id
        return CanvasTabs(chosen: active, height: CanvasBar.key) { reveal in
            HStack(spacing: 2) {
                ForEach(tabs) { tab in
                    Group {
                        if reveal != nil, width == .compact {
                            key(tab).containerRelativeFrame(.horizontal) { available, _ in min(available, 200) }
                        } else {
                            key(tab)
                        }
                    }
                    .id(tab.id)
                    .transition(.scale(scale: 0.9).combined(with: .opacity))
                }
            }
            .padding(.vertical, 1)
            .animation(theme.motion.snappy, value: tabs.map(\.id))
            .animation(theme.motion.snappy, value: active)
        } after: {
            IconButton(title: "New tab", bundle: .module, symbol: .add, identifier: "canvas.browser.newTab", size: CanvasBar.key) {
                feed.send(.newTab)
                named()
            }
        }
        .padding(.horizontal, 6).padding(.top, 4)
    }

    private func key(_ tab: BrowserWindow.Tab) -> some View {
        let shape = RoundedRectangle(cornerRadius: Radius.xs, style: .continuous)
        let title = tab.shownTitle
        return Button { feed.send(.tab(tab.id)) } label: {
            HStack(spacing: 6) {
                mark(tab).foregroundStyle(tab.active ? theme.colors.accentStrong : theme.colors.inkFaint)
                Text(title).lineLimit(1).truncationMode(.tail)
            }
            .appTextStyle(.footnote).fontWeight(.medium)
            .foregroundStyle(tab.active ? theme.colors.ink : theme.colors.inkMuted)
            .padding(.leading, 8).padding(.trailing, CanvasBar.close + 10)
            .frame(height: CanvasBar.key - 2).frame(minWidth: 80, maxWidth: 200, alignment: .leading)
            .background {
                if tab.active {
                    RaisedBackground(shape: shape, fill: theme.colors.raised, elevation: .resting)
                        .matchedGeometryEffect(id: "tab", in: thumb)
                }
            }
            .contentShape(shape)
        }
        .buttonStyle(.plain)
        .help(tab.address)
        .accessibilityLabel(Text(title))
        .accessibilityAddTraits(tab.active ? .isSelected : [])
        .accessibilityIdentifier("canvas.browser.tab.\(AccessibilityIdentifier.token(tab.id))")
        .overlay(alignment: .trailing) {
            RemoveKey(size: CanvasBar.close, title: String(localized: "Close tab", bundle: .module),
                      identifier: "canvas.browser.close.\(AccessibilityIdentifier.token(tab.id))") { feed.send(.closeTab(tab.id)) }
                .padding(.trailing, 5)
            #if os(macOS)
                .opacity(tab.active || pointed == tab.id ? 1 : 0)
            #endif
        }
        #if os(macOS)
        .points($pointed.animation(theme.motion.hover), at: tab.id)
        #endif
    }

    /// What stands before a tab's name: the spinner while it loads, or the site's icon. A site without one gets
    /// the globe on the iPhone and nothing on the Mac.
    @ContentBuilder
    private func mark(_ tab: BrowserWindow.Tab) -> some View {
        if tab.loading, onScreen {
            Spinner(size: 10).frame(width: 14)
        } else if let icon = feed.icons[tab.id] {
            Image(decorative: icon, scale: 2).resizable().interpolation(.high)
                .frame(width: 14, height: 14)
                .clipShape(RoundedRectangle(cornerRadius: 3, style: .continuous))
        } else {
            #if os(iOS)
                Image(icon: .web).font(scaled: 10, weight: .semibold).frame(width: 14)
            #endif
        }
    }
}

extension BrowserWindow.Tab {
    static let blankPage = "about:blank"

    var isBlank: Bool {
        address.isEmpty || address == Self.blankPage
    }

    var shownTitle: String {
        if isBlank { return String(localized: "New tab", bundle: .module) }
        return title.isEmpty || title == address ? URL(string: address)?.host() ?? address : title
    }
}
