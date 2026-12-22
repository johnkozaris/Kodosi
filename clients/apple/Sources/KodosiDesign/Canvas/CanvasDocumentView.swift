import KodosiBridge
import SwiftUI
import WebKit

struct CanvasDocumentView: View {
    @Environment(\.theme) private var theme
    @Environment(\.self) private var environment
    @Environment(\.openURL) private var openURL
    @Environment(\.onScreen) private var onScreen
    #if os(iOS)
        @Environment(\.scenePhase) private var scenePhase
    #endif
    @AppStorage(DocumentViewers.storageKey) private var viewers = DocumentViewers()
    let session: String
    let item: CanvasItem
    let view: CanvasItem.View
    let store: CanvasStore
    let pages: CanvasDocumentPages
    let otherComputer: String?
    @State private var page: CanvasDocumentPage?

    var body: some View {
        ZStack {
            if let page {
                if let failure = page.failure {
                    SessionStateCard(
                        symbol: .warning,
                        title: String(localized: "This did not load", bundle: .module),
                        message: failure,
                        working: false,
                    ) {
                        Button { page.retry() } label: { Text("Try again", bundle: .module) }.buttonStyle(.kodosi(.secondary))
                    }
                } else {
                    WebView(page.page)
                        .webViewLinkPreviews(.disabled)
                        .webViewBackForwardNavigationGestures(.disabled)
                        .webViewMagnificationGestures(.disabled)
                        .modifier(CanvasPageCover(kind: item.kind, ready: page.shown))
                        .task(id: page.joined) { await page.present() }
                }
            } else {
                CanvasLoading(kind: item.kind)
            }
        }
        .onAppear {
            if page == nil {
                page = pages.enter(item.key, in: session) {
                    CanvasDocumentPage(link: store.document(item, in: session), view: view, look: look,
                                       preferences: viewers.preferences(for: view))
                }
            }
            page?.links.open = openURL
            page?.links.otherComputer = otherComputer
            page?.restyle(look)
            page?.prefer(viewers.preferences(for: view))
            page?.watch(onScreen)
        }
        .onDisappear {
            if let page {
                page.watch(false)
                pages.leave(page)
            }
            page = nil
        }
        .onChange(of: onScreen) { _, onScreen in page?.watch(onScreen) }
        #if os(iOS)
            // The system may end the app while it is away.
            .onChange(of: scenePhase) { _, phase in if phase == .background { page?.leave() } }
        #endif
            .onChange(of: look) { _, look in page?.restyle(look) }
            .onChange(of: viewers.preferences(for: view)) { _, preferences in page?.prefer(preferences) }
    }

    private var look: [String: String] {
        theme.look(in: environment)
    }
}

@MainActor
public final class CanvasDocumentPages {
    private static let kept = Duration.seconds(300)
    private static let mostOpen = 4

    private struct Entry {
        let session: String
        let key: String
        let page: CanvasDocumentPage
        var closing: Task<Void, Never>?
    }

    /// An entry is either in use or waiting to close, oldest idle page first.
    private var pages: [Entry] = []
    private var sessions: Set<String>?

    public init() {}

    isolated deinit { closeAll() }

    fileprivate func enter(_ key: String, in session: String, open: () -> CanvasDocumentPage) -> CanvasDocumentPage {
        if let index = pages.lastIndex(where: { $0.session == session && $0.key == key && $0.closing != nil }) {
            var entry = pages.remove(at: index)
            entry.closing?.cancel()
            entry.closing = nil
            pages.append(entry)
            return entry.page
        }
        let page = open()
        pages.append(Entry(session: session, key: key, page: page))
        closeOldest()
        return page
    }

    public func selectedWords(of key: String, in session: String) async -> String? {
        await pages.last { $0.session == session && $0.key == key && $0.closing == nil }?.page.selectedWords()
    }

    public func keep(_ sessions: Set<String>) {
        let previous = self.sessions
        self.sessions = sessions
        close { $0.closing != nil && !sessions.contains($0.session) }
        // The runtime retires a missing session's pipe even if SwiftUI never unmounts the editor.
        if let previous {
            for entry in pages where sessions.contains(entry.session) && !previous.contains(entry.session) {
                entry.page.retry()
            }
        }
    }

    public func closeAll() {
        close { _ in true }
    }

    public func trimUnused() {
        close { $0.closing != nil }
    }

    fileprivate func leave(_ page: CanvasDocumentPage) {
        page.leave()
        guard let index = pages.firstIndex(where: { $0.page === page }) else {
            page.close()
            return
        }
        var entry = pages.remove(at: index)
        guard page.failure == nil, sessions?.contains(entry.session) != false else {
            page.close()
            return
        }
        entry.closing = Task { [weak self, weak page] in
            try? await Task.sleep(for: Self.kept)
            guard !Task.isCancelled else { return }
            self?.close { $0.page === page }
        }
        pages.append(entry)
        closeOldest()
    }

    private func closeOldest() {
        while pages.count > Self.mostOpen, let oldest = pages.first(where: { $0.closing != nil }) {
            close { $0.page === oldest.page }
        }
    }

    private func close(where remove: (Entry) -> Bool) {
        pages.removeAll {
            guard remove($0) else { return false }
            $0.closing?.cancel()
            $0.page.close()
            return true
        }
    }
}

@MainActor
@Observable
final class CanvasDocumentPage {
    nonisolated static let scheme = "kodosi-document"
    nonisolated static let policy = "default-src 'none'; script-src 'self' 'wasm-unsafe-eval'; worker-src 'self'; style-src 'self' 'unsafe-inline'; "
        + "img-src 'self' data: blob:; font-src 'self' data:; connect-src 'self'; form-action 'none'; base-uri 'none'"

    @ObservationIgnored let page: WebPage
    @ObservationIgnored let links = CanvasLinks()
    @ObservationIgnored private let link: DocumentLink
    @ObservationIgnored private let messages = PageMessages()
    @ObservationIgnored private let scripts: WKUserContentController
    @ObservationIgnored private let pause = ReloadPause()
    @ObservationIgnored private let view: CanvasItem.View
    @ObservationIgnored private var look: [String: String]
    @ObservationIgnored private var preferences: [String: Bool]
    @ObservationIgnored private var inbound: AsyncStream<Inbound>.Continuation?
    @ObservationIgnored private var receiver: Task<Void, Never>?
    @ObservationIgnored private var opener: Task<Void, Never>?
    @ObservationIgnored private var hosted = false
    private(set) var joined = false
    private(set) var shown = false
    private(set) var failure: String?

    init(link: DocumentLink, view: CanvasItem.View, look: [String: String], preferences: [String: Bool]) {
        self.link = link
        self.view = view
        self.look = look
        self.preferences = preferences
        var configuration = WebPage.Configuration()
        configuration.websiteDataStore = .nonPersistent()
        configuration.urlSchemeHandlers[URLScheme(Self.scheme)!] = ViewBundleHandler(folder: "DocumentViews", policy: Self.policy)
        configuration.upgradeKnownHostsToHTTPS = false
        scripts = configuration.userContentController
        scripts.add(messages, contentWorld: .page, name: "document")
        scripts.add(messages, contentWorld: .page, name: "ready")
        links.watch(scripts)
        page = WebPage(configuration: configuration, navigationDecider: DocumentNavigation(links: links))
        let (stream, inbound) = AsyncStream.makeStream(of: Inbound.self)
        self.inbound = inbound
        link.onFrame = { inbound.yield(.frame($0)) }
        link.onNews = { inbound.yield(.news($0)) }
        messages.frame = { link.send($0) }
        messages.ready = { [weak self] in self?.joined = true }
        receiver = Task { [weak self] in
            for await item in stream {
                guard !Task.isCancelled, let self else { return }
                await take(item)
            }
        }
        opener = Task { [weak self] in await self?.stayOpen() }
    }

    isolated deinit {
        scripts.removeAllScriptMessageHandlers()
    }

    func restyle(_ look: [String: String]) {
        guard look != self.look else { return }
        self.look = look
        Task { _ = try? await page.callJavaScript("documentHost.restyle(look)", arguments: ["look": look], contentWorld: .page) }
    }

    func prefer(_ preferences: [String: Bool]) {
        guard preferences != self.preferences else { return }
        self.preferences = preferences
        Task {
            _ = try? await page.callJavaScript("documentHost.prefer(preferences)", arguments: ["preferences": preferences], contentWorld: .page)
        }
    }

    func selectedWords() async -> String? {
        let words = try? await page.callJavaScript("return documentHost.selection()", contentWorld: .page) as? String
        return words?.isEmpty == false ? words : nil
    }

    /// What is being typed counts once its page is left.
    func leave() {
        guard hosted else { return }
        Task { _ = try? await page.callJavaScript("documentHost.leave()", contentWorld: .page) }
    }

    func close() {
        opener?.cancel()
        opener = nil
        receiver?.cancel()
        receiver = nil
        inbound?.finish()
        inbound = nil
        link.close()
    }

    func retry() {
        guard hosted else { return }
        failure = nil
        inbound?.yield(.join)
    }

    func watch(_ watched: Bool) {
        pause.watch(watched)
    }

    func present() async {
        guard joined, !shown else { return }
        try? await page.waitForCanvasDrawing()
        guard !Task.isCancelled, joined else { return }
        shown = true
    }

    private func stayOpen() async {
        let start = URL(string: "\(Self.scheme)://view/index.html")!
        var failures = 0
        while !Task.isCancelled {
            do {
                for try await _ in page.load(URLRequest(url: start)) {}
                guard !Task.isCancelled else { return }
                _ = try await page.callJavaScript(
                    """
                    window.documentHost = window.documentView.hosted(
                      { kind, theme, preferences, language, ready: () => webkit.messageHandlers.ready.postMessage(true) },
                      (frame) => webkit.messageHandlers.document.postMessage(frame),
                    );
                    """,
                    arguments: [
                        "kind": view.rawValue, "theme": look, "preferences": preferences,
                        "language": AppLanguage.current,
                    ],
                    contentWorld: .page,
                )
            } catch {
                guard !Task.isCancelled else { return }
                joined = false
                shown = false
                failures += 1
                await pause.wait(after: failures)
                continue
            }
            guard !Task.isCancelled else { return }
            hosted = true
            retry()
            let opened = ContinuousClock.now
            do {
                for try await _ in page.navigations {}
            } catch {}
            guard !Task.isCancelled else { return }
            hosted = false
            joined = false
            shown = false
            link.close()
            failures = opened.duration(to: .now) < ReloadPause.longest ? failures + 1 : 1
            await pause.wait(after: failures)
        }
    }

    private func take(_ item: Inbound) async {
        switch item {
        case .join:
            guard hosted else { return }
            do {
                try await link.open()
            } catch {
                if !Task.isCancelled { failure = error.localizedDescription }
            }
        case let .frame(frame):
            let data = frame.base64EncodedString()
            _ = try? await page.callJavaScript("documentHost.deliver(data)", arguments: ["data": data], contentWorld: .page)
        case .news(.open):
            _ = try? await page.callJavaScript("documentHost.attach()", contentWorld: .page)
        case .news(.lost), .news(.closed):
            _ = try? await page.callJavaScript("documentHost.detach()", contentWorld: .page)
        }
    }
}

private enum Inbound {
    case join
    case frame(Data)
    case news(DocumentLink.News)
}

@MainActor
private final class PageMessages: NSObject, WKScriptMessageHandler {
    var frame: (Data) -> Void = { _ in }
    var ready: () -> Void = {}

    func userContentController(_: WKUserContentController, didReceive message: WKScriptMessage) {
        if message.name == "ready" {
            ready()
        } else if let text = message.body as? String, let data = Data(base64Encoded: text) {
            frame(data)
        }
    }
}

private struct DocumentNavigation: WebPage.NavigationDeciding {
    let links: CanvasLinks

    func decidePolicy(for action: WebPage.NavigationAction, preferences _: inout WebPage.NavigationPreferences) async -> WKNavigationActionPolicy {
        guard let url = action.request.url else { return .cancel }
        if url.scheme == CanvasDocumentPage.scheme {
            return .allow
        }
        if action.navigationType == .linkActivated {
            links.follow(url)
        }
        return .cancel
    }
}
