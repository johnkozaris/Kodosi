import KodosiBridge
import SwiftUI
import UniformTypeIdentifiers
#if os(macOS)
    import AppKit
#endif

#if os(iOS)
    private let closeKey: CGFloat = 22
#else
    private let closeKey: CGFloat = 16
#endif
private let control = CanvasBar.key

public struct CanvasBrowserView: View {
    @Environment(\.theme) private var theme
    @Environment(\.horizontalSizeClass) private var width
    @AppStorage(BrowserHistory.storageKey) private var history = BrowserHistory()
    @Namespace private var thumb
    let browser: CanvasBrowser
    let feed: BrowserFeed
    let session: RuntimeSession
    var typing = false
    var ask: CanvasAsk?
    @Environment(\.displayScale) private var displayScale
    @Environment(\.onScreen) private var onScreen
    @Environment(\.scenePhase) private var scenePhase
    @State private var soundHint = false
    @State private var openingTab = false
    @State private var draft: String?
    @State private var submitted: String?
    @State private var choice = 0
    @State private var signInHelp = false
    @State private var tries = 0
    @State private var copies = 0
    #if os(macOS)
        @State private var pointedTab: String?
    #endif
    /// Grows when a field above the page gives the keyboard to it.
    @State private var keyRequest = 0
    @FocusState private var editing: Bool
    @FocusState private var answering: Bool

    public init(browser: CanvasBrowser, feed: BrowserFeed, session: RuntimeSession, typing: Bool = false, ask: CanvasAsk? = nil) {
        self.browser = browser
        self.feed = feed
        self.session = session
        self.typing = typing
        self.ask = ask
    }

    private var profile: BrowserHistory.Profile {
        feed.historyProfile(for: session, browser: browser)
    }

    private var activeTab: BrowserWindow.Tab? {
        tabs.first(where: \.active)
    }

    private var blank: Bool {
        guard let tab = activeTab else { return false }
        return tab.address.isEmpty || tab.address == Self.blankPage
    }

    private static let blankPage = "about:blank"

    private var address: String {
        let page = activeTab?.address
        return draft ?? submitted ?? (page == Self.blankPage ? "" : page ?? "")
    }

    private struct Watch: Equatable {
        let watching: Bool
        let tries: Int
    }

    private struct Wake: Equatable {
        let asleep: Bool
        let onScreen: Bool
    }

    public var body: some View {
        let showing = feed.showing
        let pictured = showing == .live || showing == .resting
        VStack(spacing: 0) {
            HStack(spacing: 4) {
                tabStrip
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
                        SessionStateCard(symbol: .eyeOff, title: String(localized: "Viewing paused", bundle: .module),
                                         message: nil, working: false) { EmptyView() }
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
                CopiedNotice(copies: copies)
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
            .clipped()
            .onGeometryChange(for: CGSize.self) { $0.size } action: { feed.viewSize = $0 }
            .onChange(of: displayScale, initial: true) { _, scale in feed.viewScale = scale }
            .onChange(of: feed.offline) { _, offline in
                if !offline, feed.failure != nil {
                    tries += 1
                }
            }
            .task(id: Watch(watching: browser.problem == nil && onScreen, tries: tries)) {
                if browser.problem == nil, onScreen {
                    await feed.watch { words in
                        Pasteboard.copy(words)
                        copies += 1
                    }
                }
            }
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
        if !feed.window.tabs.isEmpty {
            return feed.window.tabs
        }
        return browser.tabs.map { BrowserWindow.Tab(id: $0.id, title: $0.title, address: $0.url, active: $0.active, loading: false) }
    }

    private var tabStrip: some View {
        let tabs = tabs
        let active = tabs.first(where: \.active)?.id
        let plus = IconButton(title: "New tab", bundle: .module, symbol: .add, identifier: "canvas.browser.newTab", size: control) {
            feed.send(.newTab)
            nameNewTab()
        }
        return ViewThatFits(in: .horizontal) {
            HStack(spacing: 4) {
                tabKeys(tabs)
                plus
                Spacer(minLength: 0)
            }
            HStack(spacing: 4) {
                ScrollViewReader { reader in
                    SteadyScrollView(.horizontal) {
                        tabKeys(tabs, scrolling: true)
                    }
                    .scrollIndicators(.never)
                    .touchRoom(height: control)
                    .onChange(of: active, initial: true) { _, active in
                        if let active {
                            withAnimation(theme.motion.snappy) { reader.scrollTo(active) }
                        }
                    }
                }
                plus
            }
        }
        .padding(.horizontal, 6).padding(.top, 4)
    }

    private func tabKeys(_ tabs: [BrowserWindow.Tab], scrolling: Bool = false) -> some View {
        let active = tabs.first(where: \.active)?.id
        return HStack(spacing: 2) {
            ForEach(tabs) { tab in
                Group {
                    if scrolling, width == .compact {
                        tabKey(tab).containerRelativeFrame(.horizontal) { available, _ in min(available, 200) }
                    } else {
                        tabKey(tab)
                    }
                }
                .id(tab.id)
                .transition(.scale(scale: 0.9).combined(with: .opacity))
            }
        }
        .padding(.vertical, 1)
        .animation(theme.motion.snappy, value: tabs.map(\.id))
        .animation(theme.motion.snappy, value: active)
    }

    private func tabKey(_ tab: BrowserWindow.Tab) -> some View {
        let shape = RoundedRectangle(cornerRadius: Radius.xs, style: .continuous)
        let title = Self.title(of: tab)
        return Button { feed.send(.tab(tab.id)) } label: {
            HStack(spacing: 6) {
                tabMark(tab).foregroundStyle(tab.active ? theme.colors.accentStrong : theme.colors.inkFaint)
                Text(title).lineLimit(1).truncationMode(.tail)
            }
            .appTextStyle(.footnote).fontWeight(.medium)
            .foregroundStyle(tab.active ? theme.colors.ink : theme.colors.inkMuted)
            .padding(.leading, 8).padding(.trailing, closeKey + 10)
            .frame(height: control - 2).frame(minWidth: 80, maxWidth: 200, alignment: .leading)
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
            RemoveKey(size: closeKey, title: String(localized: "Close tab", bundle: .module),
                      identifier: "canvas.browser.close.\(AccessibilityIdentifier.token(tab.id))") { feed.send(.closeTab(tab.id)) }
                .padding(.trailing, 5)
            #if os(macOS)
                .opacity(tab.active || pointedTab == tab.id ? 1 : 0)
            #endif
        }
        #if os(macOS)
        .onHover { inside in
            withAnimation(theme.motion.hover) {
                if inside {
                    pointedTab = tab.id
                } else if pointedTab == tab.id {
                    pointedTab = nil
                }
            }
        }
        #endif
    }

    /// What stands before a tab's name: the spinner while it loads, or the site's icon. A site without one gets
    /// the globe on the iPhone and nothing on the Mac.
    @ContentBuilder
    private func tabMark(_ tab: BrowserWindow.Tab) -> some View {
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

    private static func title(of tab: BrowserWindow.Tab) -> String {
        if tab.address.isEmpty || tab.address == blankPage {
            return String(localized: "New tab", bundle: .module)
        }
        if !tab.title.isEmpty, tab.title != tab.address {
            return tab.title
        }
        return URL(string: tab.address)?.host() ?? tab.address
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
                suggestionList(suggestions)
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

    private enum Suggestion: Identifiable, Equatable {
        case words(String)
        case page(BrowserHistory.Page)

        var id: String {
            switch self {
            case let .words(words): "words:\(words)"
            case let .page(page): page.address
            }
        }
    }

    private var suggestions: [Suggestion] {
        let typed = address.trimmingCharacters(in: .whitespaces)
        guard editing, !typed.isEmpty, typed != activeTab?.address else { return [] }
        return [.words(typed)] + history.matches(typed, in: profile).filter { $0.address != typed }.map(Suggestion.page)
    }

    private func suggestionList(_ suggestions: [Suggestion]) -> some View {
        let shape = RoundedRectangle(cornerRadius: Radius.md, style: .continuous)
        return VStack(alignment: .leading, spacing: 1) {
            ForEach(suggestions.enumerated(), id: \.element.id) { index, suggestion in
                Button { open(suggestion) } label: {
                    suggestionRow(suggestion).background {
                        if index == choice {
                            RoundedRectangle(cornerRadius: Radius.sm, style: .continuous)
                                .fill(theme.colors.ink.opacity(0.08))
                                .matchedGeometryEffect(id: "suggestion", in: thumb)
                        }
                    }
                }
                .buttonStyle(.plain)
                .onHover { inside in
                    if inside {
                        choice = index
                    }
                }
                .accessibilityAddTraits(index == choice ? .isSelected : [])
                .accessibilityIdentifier("canvas.browser.suggestion.\(index)")
            }
        }
        .padding(4)
        .fixedSize(horizontal: false, vertical: true)
        .background { RaisedBackground(shape: shape, fill: theme.colors.raised, elevation: .lifted) }
        .animation(theme.motion.snappy, value: choice)
    }

    private func suggestionRow(_ suggestion: Suggestion) -> some View {
        HStack(spacing: 8) {
            switch suggestion {
            case let .words(words):
                let searches = Self.searches(words)
                Image(icon: searches ? .search : .web).font(scaled: 10.5, weight: .semibold)
                    .foregroundStyle(theme.colors.inkFaint).frame(width: 14)
                Text(words).foregroundStyle(theme.colors.ink).lineLimit(1).truncationMode(.middle)
                if searches {
                    Text("Search with Google", bundle: .module).foregroundStyle(theme.colors.inkFaint).lineLimit(1)
                        .layoutPriority(-1)
                }
            case let .page(page):
                let bare = BrowserHistory.bare(page.address)
                Image(icon: .history).font(scaled: 10.5, weight: .semibold)
                    .foregroundStyle(theme.colors.inkFaint).frame(width: 14)
                Text(page.title.isEmpty ? bare : page.title).foregroundStyle(theme.colors.ink).lineLimit(1)
                Text(bare).foregroundStyle(theme.colors.inkFaint).lineLimit(1).truncationMode(.middle).layoutPriority(-1)
            }
            Spacer(minLength: 0)
        }
        .appTextStyle(.footnote)
        .padding(.horizontal, 8).frame(height: control)
        .contentShape(Rectangle())
    }

    private static func searches(_ words: String) -> Bool {
        if words.contains("://") || words.hasPrefix("about:") || words.hasPrefix("data:") {
            return false
        }
        let host = words.prefix { !"/?#".contains($0) }
        if words.contains(where: \.isWhitespace) || host.isEmpty || host.contains("@") {
            return true
        }
        if host.hasPrefix("[") {
            return false
        }
        var name = host
        var port = false
        if let colon = host.lastIndex(of: ":") {
            let digits = host[host.index(after: colon)...]
            guard digits.allSatisfy(\.isASCIIDigit) else { return true }
            name = host[..<colon]
            port = !digits.isEmpty
        }
        let labels = name.lowercased().split(separator: ".", omittingEmptySubsequences: false)
        let last = labels.last ?? ""
        let address = labels.count == 4 && labels.allSatisfy { label in
            (1 ... 3).contains(label.count) && label.allSatisfy(\.isASCIIDigit) && (label.count == 1 || label.first != "0")
                && (Int(label) ?? 256) <= 255
        }
        let local = last == "localhost" || last == "local" || address || (labels.count == 1 && port)
        let domain = labels.count > 1 && last.utf8.count >= 2 && last.allSatisfy(\.isLetter)
        return !local && !domain
    }

    private func move(_ step: Int, in suggestions: [Suggestion]) -> KeyPress.Result {
        guard !suggestions.isEmpty else { return .ignored }
        choice = (choice + step + suggestions.count) % suggestions.count
        return .handled
    }

    private func nameNewTab() {
        openingTab = true
        draft = ""
        editing = true
    }

    private func open(_ suggestion: Suggestion?) {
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

private struct DownloadNotice: View {
    @Environment(\.theme) private var theme
    let download: BrowserWindow.Download
    let session: RuntimeSession
    let dismiss: () -> Void

    var body: some View {
        let message = if !download.done {
            String(localized: "Downloading \(download.fileName)", bundle: .module)
        } else if let host = session.otherComputer {
            String(localized: "Downloaded \(download.fileName) on \(host)", bundle: .module)
        } else {
            String(localized: "Downloaded \(download.fileName)", bundle: .module)
        }
        HStack(alignment: download.done ? .firstTextBaseline : .center, spacing: 9) {
            if download.done {
                Image(icon: .check).font(scaled: 10, weight: .bold).foregroundStyle(theme.colors.ready)
            } else {
                Spinner(size: 12)
            }
            VStack(alignment: .leading, spacing: 5) {
                Text(message).foregroundStyle(theme.colors.ink).lineLimit(1).truncationMode(.middle)
                #if os(macOS)
                    if let file = download.localFile(in: session) {
                        Button {
                            NSWorkspace.shared.activateFileViewerSelecting([file])
                            dismiss()
                        } label: {
                            Text("Show in Finder", bundle: .module).foregroundStyle(theme.colors.accentStrong)
                        }
                        .buttonStyle(.plain)
                        .accessibilityIdentifier("canvas.browser.reveal")
                    }
                #endif
            }
            RemoveKey(size: closeKey, title: String(localized: "Dismiss", bundle: .module),
                      identifier: "canvas.browser.dismissDownload", action: dismiss)
        }
        .appTextStyle(.footnote)
        .padding(.horizontal, 12).padding(.vertical, 9)
        .raised(Radius.lg, fill: theme.colors.lifted, elevation: .floating)
        .accessibilityIdentifier("canvas.browser.download")
        .onChange(of: download, initial: true) { _, _ in
            AccessibilityNotification.Announcement(message).post()
        }
    }
}

private struct GettingBrowser: View {
    @Environment(\.theme) private var theme
    let percent: Int

    var body: some View {
        VStack(spacing: 10) {
            Spinner(size: 18)
            Text("Getting the browser, \(percent)%", bundle: .module)
                .appTextStyle(.footnote).monospacedDigit().foregroundStyle(theme.colors.inkMuted)
        }
    }
}

private extension Character {
    var isASCIIDigit: Bool {
        isASCII && isWholeNumber
    }
}

private struct BrowserFilePicker: View {
    let feed: BrowserFeed
    let chooser: BrowserWindow.Chooser
    @State private var picking = false

    var body: some View {
        Color.clear
            .onAppear { picking = true }
            .fileImporter(isPresented: $picking, allowedContentTypes: [.item], allowsMultipleSelection: chooser.several) { result in
                Task { await feed.give((try? result.get()) ?? [], to: chooser) }
            } onCancellation: {
                Task { await feed.give([], to: chooser) }
            }
    }
}
