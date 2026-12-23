import KodosiBridge
import SwiftUI

private let control = CanvasBar.key

struct CanvasBrowserView: View {
    @Environment(\.theme) private var theme
    @Environment(\.horizontalSizeClass) private var width
    @AppStorage(BrowserHistory.storageKey) private var history = BrowserHistory()
    @Namespace private var thumb
    let browser: CanvasBrowser
    let feed: BrowserFeed
    let session: RuntimeSession
    var typing = false
    var ask: CanvasAsk?
    @Environment(\.onScreen) private var onScreen
    @Environment(\.scenePhase) private var scenePhase
    @State private var soundHint = false
    @State private var openingTab = false
    @State private var draft: String?
    @State private var submitted: String?
    @State private var choice = 0
    @State private var signInHelp = false
    @State private var tries = 0
    /// Grows when a field above the page gives the keyboard to it.
    @State private var keyRequest = 0
    @FocusState private var editing: Bool
    @FocusState private var answering: Bool

    private var profile: BrowserHistory.Profile {
        feed.historyProfile(for: session, browser: browser)
    }

    private var activeTab: BrowserWindow.Tab? {
        tabs.first(where: \.active)
    }

    private var blank: Bool {
        activeTab?.isBlank == true
    }

    private var address: String {
        draft ?? submitted ?? (blank ? "" : activeTab?.address ?? "")
    }

    private struct Wake: Equatable {
        let asleep: Bool
        let onScreen: Bool
    }

    var body: some View {
        let showing = feed.showing
        let pictured = showing == .live || showing == .resting
        VStack(spacing: 0) {
            HStack(spacing: 4) {
                BrowserTabs(feed: feed, tabs: tabs, named: nameNewTab)
                #if os(iOS)
                    if width == .compact, browser.ownSignIns {
                        SharedBrowserKey(height: control - 6)
                    }
                    HStack(spacing: 4) { pageKeys }.padding(.trailing, 6)
                #endif
            }
            .disabled(browser.state != .awake)
            bar.zIndex(1)
            ZStack {
                theme.colors.terminal
                if onScreen || pictured {
                    BrowserPicture(feed: feed, shows: pictured && !blank, resting: showing == .resting)
                }
                if onScreen, pictured, browser.state == .awake {
                    BrowserInputArea(feed: feed, typing: typing, keyRequest: keyRequest, ask: ask)
                        .allowsHitTesting(feed.window.dialog == nil)
                }
                if onScreen, showing == .live {
                    BrowserPointersLayer(feed: feed)
                    AgentHighlightLayer(browser: browser, feed: feed)
                    AgentPointerLayer(browser: browser, feed: feed)
                }
                if !showing.speaks, blank, activeTab?.loading == false, browser.state == .awake {
                    Image(icon: .browserA).font(.system(size: 34, weight: .light))
                        .foregroundStyle(theme.colors.inkFaint.opacity(0.6))
                        .allowsHitTesting(false)
                        .transition(.opacity)
                } else if !onScreen, !showing.speaks {
                    if !pictured {
                        SessionStateCard(symbol: .eyeOff, title: String(localized: "Viewing paused", bundle: .module))
                            .accessibilityIdentifier("canvas.browser.paused")
                    }
                } else if !showing.speaks, browser.state == .starting, let getting = browser.getting {
                    GettingBrowser(percent: getting).transition(.opacity)
                } else {
                    VideoCover(showing: showing, computer: session.hostLabel, failed: String(localized: "Can't show the page", bundle: .module),
                               failure: feed.failure ?? feed.problem, identifier: "canvas.browser")
                    {
                        tries += 1
                        Task { await feed.wake() }
                    }
                }
                if soundHint, feed.waitingForSound {
                    Text("If there’s no sound, pause the video and play it again.", bundle: .module)
                        .appTextStyle(.footnote).foregroundStyle(theme.colors.ink)
                        .multilineTextAlignment(.center)
                        .padding(.horizontal, 16).padding(.vertical, 9)
                        .raisedCapsule(fill: theme.colors.lifted, elevation: .floating)
                        .frame(maxHeight: .infinity, alignment: .top)
                        .padding(12).allowsHitTesting(false)
                        .transition(.opacity)
                }
                if onScreen, showing == .live || feed.window.dialog != nil {
                    BrowserPartsLayer(feed: feed, answering: $answering, ask: ask)
                }
            }
            .overlay(alignment: .topTrailing) {
                if onScreen, showing == .live, let download = feed.download {
                    DownloadNotice(download: download, session: session) { feed.dismissDownload(download) }
                        .padding(12)
                }
            }
            .animation(theme.motion.fade, value: showing)
            .watches(feed, runs: browser.problem == nil && onScreen, tries: $tries)
            .task(id: Wake(asleep: browser.state == .asleep, onScreen: onScreen)) {
                if browser.state == .asleep, browser.problem == nil, onScreen {
                    await feed.wakeIfAsleep()
                }
            }
            .background {
                if onScreen, let chooser = feed.window.chooser {
                    BrowserFilePicker(feed: feed, chooser: chooser)
                        .id(chooser.id)
                }
            }
        }
        .animation(theme.motion.fade, value: browser.state)
        .animation(theme.motion.fade, value: soundHint)
        .onChange(of: onScreen) { _, visible in
            if !visible {
                feed.mute()
            }
        }
        .onChange(of: scenePhase) { _, phase in
            if phase == .background {
                feed.mute()
            } else if phase == .active, onScreen {
                feed.requestMissingPicture()
            }
        }
        .task(id: feed.waitingForSound) {
            soundHint = false
            guard feed.waitingForSound else { return }
            try? await Task.sleep(for: .seconds(1))
            guard !Task.isCancelled, feed.waitingForSound else { return }
            soundHint = true
            try? await Task.sleep(for: .seconds(4))
            if !Task.isCancelled {
                soundHint = false
            }
        }
        #if os(macOS)
        .task(id: feed.asksAddress) {
            // The chat beside the canvas keeps the keyboard until something takes it.
            guard feed.asksAddress else { return }
            feed.asksAddress = false
            nameNewTab()
        }
        #endif
        .onChange(of: activeTab?.id) {
            // New tab focuses the field before the browser acknowledges the tab.
            if !openingTab || !blank {
                editing = false
                draft = nil
            }
            openingTab = false
            submitted = nil
        }
        .onChange(of: activeTab?.address) { submitted = nil }
        .onChange(of: activeTab?.loading) { _, loading in
            // Opening the same address again changes no address.
            if loading != true {
                submitted = nil
            }
        }
        .onChange(of: feed.window.dialog?.id) {
            if answering {
                keyRequest += 1
            }
        }
        .onChange(of: editing) { _, active in
            draft = active ? address : nil
        }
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

    /// Sound on this device and the help for signing in. With ad blocking they are the keys of the page: the
    /// Mac keeps the three together after the address, and the iPhone keeps these two beside its tabs.
    @ContentBuilder
    private var pageKeys: some View {
        IconButton(title: feed.listening ? "Mute on this device" : "Turn on sound on this device", bundle: .module,
                   symbol: feed.listening ? .speaker.fill : .speaker, identifier: "canvas.browser.sound",
                   size: max(control, 26), active: feed.listening)
        {
            feed.toggleSound()
        }
        .disabled(feed.window.selection == nil || feed.offline || !onScreen)
        IconButton(title: "Sign-in options", bundle: .module, symbol: .key, identifier: "canvas.browser.signIns",
                   size: max(control, 26), open: signInHelp) { signInHelp.toggle() }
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

    private var tabs: [BrowserWindow.Tab] {
        feed.window.tabs.isEmpty ? browser.windowTabs : feed.window.tabs
    }

    private var bar: some View {
        let awake = browser.state == .awake
        return HStack(spacing: 2) {
            HStack(spacing: 2) {
                if width != .compact || !editing {
                    Group {
                        IconButton(title: "Back", bundle: .module, symbol: .chevronLeft, identifier: "canvas.browser.back", size: control) {
                            feed.send(.back)
                        }
                        IconButton(title: "Forward", bundle: .module, symbol: .chevronRight, identifier: "canvas.browser.forward", size: control) {
                            feed.send(.forward)
                        }
                        IconButton(title: "Reload", bundle: .module, symbol: .refresh, identifier: "canvas.browser.reload", size: control) {
                            feed.send(.reload)
                        }
                    }
                    .disabled(!awake)
                }
                addressField.disabled(browser.problem != nil)
                Group {
                    BrowserAdblockKey(
                        adblock: feed.window.adblock,
                        blocked: activeTab?.blocked ?? 0,
                        address: activeTab?.address ?? "",
                        size: control,
                    ) { enabled, site in
                        feed.send(.adblock(enabled: enabled, site: site))
                    }
                    .padding(.leading, 4)
                    #if os(macOS)
                        pageKeys
                    #endif
                }
                .disabled(!awake)
            }
            if browser.ownSignIns, width != .compact {
                SharedBrowserKey(height: control - 6)
            }
            Spacer(minLength: 0)
        }
        .padding(.horizontal, 6).frame(height: control + 8)
    }

    private var site: String? {
        guard width == .compact, !editing, address == activeTab?.address,
              let url = URL(string: address), let scheme = url.scheme?.lowercased(),
              scheme == "https" || scheme == "http", let host = url.host(), !host.isEmpty else { return nil }
        return url.port.map { "\(host):\($0)" } ?? host
    }

    private var addressField: some View {
        let site = site
        let suggestions = suggestions
        return HStack(spacing: 6) {
            Image(icon: editing ? .search : secure ? .lock.fill : .web).font(scaled: 9.5, weight: .semibold)
                .foregroundStyle(theme.colors.inkFaint)
            // A field hands its text back once more as it loses the keyboard. The address follows the page by then.
            TextField(String(localized: "Search or enter an address", bundle: .module),
                      text: Binding(get: { address }, set: { draft = editing ? $0 : nil }))
                .textFieldStyle(.plain).appTextStyle(.footnote).foregroundStyle(site == nil ? theme.colors.ink : .clear)
                .overlay(alignment: .leading) {
                    if let site {
                        Text(verbatim: site).appTextStyle(.footnote).foregroundStyle(theme.colors.ink)
                            .lineLimit(1).minimumScaleFactor(0.85).truncationMode(.middle)
                            .allowsHitTesting(false).accessibilityHidden(true)
                    }
                }
                .focused($editing)
            #if os(iOS)
                .keyboardType(.URL).textInputAutocapitalization(.never).autocorrectionDisabled().submitLabel(.go)
            #endif
                .onSubmit { open(suggestions.indices.contains(choice) ? suggestions[choice] : nil) }
                .onKeyPress(.downArrow) { move(1, in: suggestions) }
                .onKeyPress(.upArrow) { move(-1, in: suggestions) }
                .onKeyPress(.escape) {
                    guard editing else { return .ignored }
                    editing = false
                    submitted = nil
                    draft = nil
                    return .handled
                }
                .onChange(of: address) { choice = 0 }
                .accessibilityIdentifier("canvas.browser.address")
        }
        .padding(.horizontal, 10).frame(height: control - 2).frame(maxWidth: 620).wellCapsule()
        .overlay(alignment: .topLeading) {
            if !suggestions.isEmpty {
                BrowserSuggestions(suggestions: suggestions, choice: $choice, open: open)
                    .offset(y: control + 2)
                    .transition(.opacity)
            }
        }
        .animation(theme.motion.fade, value: suggestions.isEmpty)
        .padding(.leading, 4)
        .layoutPriority(1)
    }

    private var secure: Bool {
        activeTab?.address.hasPrefix("https://") == true
    }

    private var suggestions: [BrowserSuggestion] {
        let typed = address.trimmingCharacters(in: .whitespaces)
        guard editing, !typed.isEmpty, typed != activeTab?.address else { return [] }
        return [.words(typed)] + history.matches(typed, in: profile).filter { $0.address != typed }.map(BrowserSuggestion.page)
    }

    private func move(_ step: Int, in suggestions: [BrowserSuggestion]) -> KeyPress.Result {
        guard !suggestions.isEmpty else { return .ignored }
        choice = (choice + step + suggestions.count) % suggestions.count
        return .handled
    }

    private func nameNewTab() {
        openingTab = true
        draft = ""
        editing = true
    }

    private func open(_ suggestion: BrowserSuggestion?) {
        let target = switch suggestion {
        case let .page(page): page.address
        case let .words(words): words
        case nil: address.trimmingCharacters(in: .whitespaces)
        }
        guard !target.isEmpty else { return }
        editing = false
        keyRequest += 1
        submitted = target
        draft = nil
        feed.send(.open(target))
    }
}
