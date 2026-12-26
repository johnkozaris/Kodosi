import KodosiBridge
import SwiftUI

private let control = CanvasBar.key

/// The keys of the page and its address, with what the person types there.
struct BrowserBar: View {
    @Environment(\.theme) private var theme
    @Environment(\.horizontalSizeClass) private var width
    let browser: CanvasBrowser
    let session: RuntimeSession
    let feed: BrowserFeed
    let tab: BrowserWindow.Tab?
    let history: BrowserHistory
    let profile: BrowserHistory.Profile
    let newTabs: Int
    /// An address is on its way, so the page gets the keyboard.
    let sent: () -> Void
    @State private var openingTab = false
    @State private var draft: String?
    @State private var submitted: String?
    @State private var choice = 0
    @FocusState private var editing: Bool

    private var blank: Bool {
        tab?.isBlank == true
    }

    private var address: String {
        draft ?? submitted ?? (blank ? "" : tab?.address ?? "")
    }

    var body: some View {
        let awake = browser.state == .awake
        HStack(spacing: 2) {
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
                #if os(macOS)
                    if !feed.window.downloads.isEmpty {
                        BrowserDownloads(feed: feed, session: session)
                    }
                #endif
                Group {
                    BrowserAdblockKey(
                        adblock: feed.window.adblock,
                        blocked: tab?.blocked ?? 0,
                        address: tab?.address ?? "",
                        size: control,
                    ) { enabled, site in
                        feed.send(.adblock(enabled: enabled, site: site))
                    }
                    .padding(.leading, 4)
                    #if os(macOS)
                        BrowserPageKeys(browser: browser, feed: feed)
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
        .onChange(of: newTabs) { nameNewTab() }
        #if os(macOS)
            .task(id: feed.asksAddress) {
                // The chat beside the canvas keeps the keyboard until something takes it.
                guard feed.asksAddress else { return }
                feed.asksAddress = false
                nameNewTab()
            }
        #endif
            .onChange(of: tab?.id) {
                // New tab focuses the field before the browser acknowledges the tab.
                if !openingTab || !blank {
                    editing = false
                    draft = nil
                }
                openingTab = false
                submitted = nil
            }
            .onChange(of: tab?.address) { submitted = nil }
            .onChange(of: tab?.loading) { _, loading in
                // Opening the same address again changes no address.
                if loading != true {
                    submitted = nil
                }
            }
            .onChange(of: editing) { _, active in
                draft = active ? address : nil
            }
    }

    private var site: String? {
        guard width == .compact, !editing, address == tab?.address,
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
        tab?.address.hasPrefix("https://") == true
    }

    private var suggestions: [BrowserSuggestion] {
        let typed = address.trimmingCharacters(in: .whitespaces)
        guard editing, !typed.isEmpty, typed != tab?.address else { return [] }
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
        sent()
        submitted = target
        draft = nil
        feed.send(.open(target))
    }
}
