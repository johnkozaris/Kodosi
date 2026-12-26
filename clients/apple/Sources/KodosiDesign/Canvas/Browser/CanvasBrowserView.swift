import KodosiBridge
import SwiftUI

/// The shared browser of a session: its tabs, the address and the page.
struct CanvasBrowserView: View {
    @Environment(\.theme) private var theme
    @Environment(\.horizontalSizeClass) private var width
    @Environment(\.lowCanvas) private var low
    @AppStorage(BrowserHistory.storageKey) private var history = BrowserHistory()
    let browser: CanvasBrowser
    let feed: BrowserFeed
    let thing: MarkedThing
    let typing: Bool
    let ask: CanvasAsk?
    /// Grows when the person opens a tab. It has no address yet, so the field asks for one.
    @State private var newTabs = 0
    /// Grows when a field above the page gives the keyboard to it.
    @State private var keyRequest = 0
    /// The person writes in the page with the keys of a computer.
    @State private var writes = false

    private var profile: BrowserHistory.Profile {
        feed.historyProfile(for: thing.session, browser: browser)
    }

    private var tabs: [BrowserWindow.Tab] {
        feed.window.tabs.isEmpty ? browser.windowTabs : feed.window.tabs
    }

    /// The keyboard belongs to the page or to its marks, and not to the address.
    private var writesInPage: Bool {
        typing || thing.pages.isOpen(on: thing.session.id)
    }

    var body: some View {
        let tab = tabs.first(where: \.active)
        VStack(spacing: 0) {
            if !low || !writesInPage {
                HStack(spacing: 4) {
                    BrowserTabs(feed: feed, tabs: tabs) { newTabs += 1 }
                    #if os(iOS)
                        if width == .compact, browser.ownSignIns {
                            SharedBrowserKey(height: CanvasBar.key - 6)
                        }
                        HStack(spacing: 4) { BrowserPageKeys(browser: browser, feed: feed) }.padding(.trailing, 6)
                    #endif
                }
                .disabled(browser.state != .awake)
                BrowserBar(browser: browser, session: thing.session, feed: feed, tab: tab, history: history, profile: profile, newTabs: newTabs) { keyRequest += 1 }
                    .zIndex(1)
            }
            BrowserPage(browser: browser, feed: feed, session: thing.session, blank: tab?.isBlank == true, loading: tab?.loading,
                        typing: typing, ask: ask, keyRequest: $keyRequest, writes: $writes)
                .marked(thing, by: PictureCamera(shows: .address(thing.shown.address ?? "")) { [thing] in
                    try await thing.store.files.browser(in: thing.session.id)
                }, typing: typing || writes)
        }
        .animation(theme.motion.fade, value: browser.state)
        // Clearing site data can reopen the same pages under new tab IDs.
        .onChange(of: browser.tabs.map(\.url)) { old, _ in
            let before = Set(old)
            for tab in browser.tabs where !before.contains(tab.url) {
                history.visit(tab.url, title: tab.title, in: profile)
            }
        }
        .onChange(of: browser.tabs.map(\.title)) {
            for tab in browser.tabs {
                history.name(tab.url, title: tab.title, in: profile)
            }
        }
    }
}

/// Sound on this device and the help for signing in. With ad blocking they are the keys of the page: the
/// Mac keeps the three together after the address, and the iPhone keeps these two beside its tabs.
struct BrowserPageKeys: View {
    @Environment(\.theme) private var theme
    @Environment(\.onScreen) private var onScreen
    let browser: CanvasBrowser
    let feed: BrowserFeed
    @State private var signInHelp = false

    var body: some View {
        IconButton(title: feed.listening ? "Mute on this device" : "Turn on sound on this device", bundle: .module,
                   symbol: feed.listening ? .speaker.fill : .speaker, identifier: "canvas.browser.sound",
                   size: max(CanvasBar.key, 26), active: feed.listening)
        {
            feed.toggleSound()
        }
        .disabled(feed.window.selection == nil || feed.offline || !onScreen)
        IconButton(title: "Sign-in options", bundle: .module, symbol: .key, identifier: "canvas.browser.signIns",
                   size: max(CanvasBar.key, 26), open: signInHelp) { signInHelp.toggle() }
            .popover(isPresented: $signInHelp) {
                VStack(alignment: .leading, spacing: 8) {
                    Text("Sign-in options", bundle: .module).fontWeight(.semibold)
                    Text("Passkeys aren’t available here. On the site, choose another option like a code or approval in its app.", bundle: .module)
                    if browser.ownSignIns {
                        Text(SharedBrowserKey.explanation)
                    } else {
                        Text("For private sessions, you can copy sign-ins in Settings › Browser on the computer running this session.",
                             bundle: .module)
                    }
                }
                .appTextStyle(.footnote).foregroundStyle(theme.colors.ink)
                .fixedSize(horizontal: false, vertical: true)
                .frame(width: 260).padding(14)
                .presentationCompactAdaptation(.popover)
            }
    }
}
