import KodosiBridge
import SwiftUI
import WebKit

/// A page of Kodosi's own in a web view, such as the notes or what shows a document. It hears the calls of the app in their
/// order, and it opens again when it stopped.
@MainActor
@Observable
class HostedPage {
    struct Kind: Sendable {
        static let document = Kind(name: "document", folder: "DocumentViews", isSealed: true)
        static let marks = Kind(name: "marks", folder: "NotesViews")
        static let notes = Kind(name: "notes", folder: "NotesViews")

        let name: String
        let folder: String
        var isSealed = false

        var scheme: String { "kodosi-\(name)" }
    }

    private struct Call: Sendable {
        let script: String
        let values: [String: any Sendable]
    }

    @ObservationIgnored let page: WebPage
    /// It hears calls.
    @ObservationIgnored private(set) var isHosted = false
    /// It said that it shows something.
    private(set) var ready = false
    @ObservationIgnored private let kind: Kind
    @ObservationIgnored private let scripts: WKUserContentController
    @ObservationIgnored private let pause = ReloadPause()
    @ObservationIgnored private let calls: AsyncStream<Call>.Continuation
    @ObservationIgnored private var look: [String: String]
    @ObservationIgnored private var scale: Double
    @ObservationIgnored private var tasks: [Task<Void, Never>] = []

    var scheme: String { kind.scheme }

    init(_ kind: Kind, look: [String: String], scale: Double = 1, links: CanvasLinks? = nil, typing: PageTyping? = nil) {
        self.kind = kind
        self.look = look
        self.scale = scale
        var configuration = WebPage.Configuration()
        configuration.websiteDataStore = .nonPersistent()
        configuration.urlSchemeHandlers[URLScheme(kind.scheme)!] = ViewBundleHandler(folder: kind.folder, isSealed: kind.isSealed)
        configuration.upgradeKnownHostsToHTTPS = false
        scripts = configuration.userContentController
        links?.watch(scripts)
        typing?.watch(scripts)
        page = WebPage(configuration: configuration, navigationDecider: CanvasNavigation(links: links) { $0.scheme == kind.scheme })
        let (stream, calls) = AsyncStream.makeStream(of: Call.self)
        self.calls = calls
        let ears = Ears(self)
        scripts.add(ears, contentWorld: .page, name: "tell")
        scripts.addScriptMessageHandler(ears, contentWorld: .page, name: "ask")
        tasks = [
            Task { [weak self] in
                for await call in stream {
                    await self?.make(call)
                }
            },
            Task { [weak self] in await self?.stayOpen() },
        ]
    }

    isolated deinit {
        scripts.removeAllScriptMessageHandlers()
    }

    /// What the page gets beside its look, its scale and its language: the inside of an object in its script, and the values in it. There
    /// it can `tell(type, data)` something, and `ask(type, data)` for an answer.
    var options: (script: String, values: [String: any Sendable]) { ("", [:]) }

    func hear(_: String, _: Any?) {}

    func answer(_: String, _: Any?) async throws -> Any? { nil }

    /// The page runs, for the first time or again.
    func opened() {}

    func stopped() {}

    /// Calls the page while it runs.
    nonisolated func call(_ script: String, _ values: [String: any Sendable] = [:]) {
        calls.yield(Call(script: script, values: values))
    }

    /// Waits for something that takes the page a while, two seconds at the most.
    func wait(for promise: String) async {
        guard isHosted else { return }
        let script = "await Promise.race([\(promise), new Promise((late) => setTimeout(late, 2000))])"
        _ = try? await page.callJavaScript(script, contentWorld: .page)
    }

    func restyle(_ look: [String: String]) {
        guard look != self.look else { return }
        self.look = look
        call("restyle(look)", ["look": look])
    }

    /// Its letters have another size.
    func rescale(_ scale: Double) {
        guard scale != self.scale else { return }
        self.scale = scale
        call("rescale(scale)", ["scale": scale])
    }

    /// Somebody looks at it. Out of sight a page that stopped waits with its new start.
    func watch(_ watched: Bool) {
        pause.watch(watched)
    }

    var isWatched: Bool { pause.watched }

    /// Nobody needs the page any more, and nothing that it says counts.
    func close() {
        scripts.removeAllScriptMessageHandlers()
        tasks.forEach { $0.cancel() }
        tasks = []
        calls.finish()
    }

    private func make(_ call: Call) async {
        guard isHosted else { return }
        _ = try? await page.callJavaScript("\(kind.name)Host.\(call.script)", arguments: call.values, contentWorld: .page)
    }

    private func stayOpen() async {
        await pause.keepOpen(page, scheme: kind.scheme) {
            let (script, values) = options
            _ = try await page.callJavaScript(
                """
                const tell = (type, data) => webkit.messageHandlers.tell.postMessage({ type, data });
                const ask = (type, data) => webkit.messageHandlers.ask.postMessage({ type, data });
                window.\(kind.name)Host = window.\(kind.name)View.hosted(
                  { theme, language, scale, ready: () => tell("ready"), \(script) },
                  (frame) => tell("frame", frame),
                );
                """,
                arguments: values.merging(["theme": look, "language": AppLanguage.current, "scale": scale]) { own, _ in own },
                contentWorld: .page,
            )
        } opened: {
            isHosted = true
            opened()
        } closed: {
            (isHosted, ready) = (false, false)
            stopped()
        }
    }

    fileprivate func heard(_ type: String, _ data: Any?) {
        if type == "ready" {
            ready = true
        } else {
            hear(type, data)
        }
    }
}

/// Hears what a page says. The web view keeps it, so it does not keep the page.
@MainActor
private final class Ears: NSObject, WKScriptMessageHandler, WKScriptMessageHandlerWithReply {
    private weak var page: HostedPage?

    init(_ page: HostedPage) {
        self.page = page
    }

    private func said(_ message: WKScriptMessage) -> (type: String, data: Any?)? {
        guard message.frameInfo.isMainFrame, let said = message.body as? [String: Any], let type = said["type"] as? String else { return nil }
        return (type, said["data"])
    }

    func userContentController(_: WKUserContentController, didReceive message: WKScriptMessage) {
        guard let (type, data) = said(message) else { return }
        page?.heard(type, data)
    }

    func userContentController(
        _: WKUserContentController, didReceive message: WKScriptMessage, replyHandler: @escaping @MainActor @Sendable (Any?, String?) -> Void,
    ) {
        guard let (type, data) = said(message) else { return replyHandler(nil, nil) }
        Task { [page] in
            let answer = try? await page?.answer(type, data)
            replyHandler(answer ?? NSNull(), nil)
        }
    }
}

@MainActor
private final class ReloadPause {
    private static let longest = Duration.seconds(60)

    private(set) var watched = false
    private var seenAgain = false
    private var waking: AsyncStream<Void>.Continuation?

    func watch(_ watched: Bool) {
        let again = watched && !self.watched
        self.watched = watched
        if again {
            seenAgain = true
            waking?.finish()
        }
    }

    /// Keeps a bundled page open. A page that stopped loads and starts again, later each time when it stopped soon.
    func keepOpen(
        _ page: WebPage, scheme: String, start: () async throws -> Void, opened: () -> Void, closed: () -> Void,
    ) async {
        let address = URL(string: "\(scheme)://view/index.html")!
        var failures = 0
        while !Task.isCancelled {
            var since: ContinuousClock.Instant?
            do {
                for try await _ in page.load(URLRequest(url: address)) {}
                guard !Task.isCancelled else { return }
                try await start()
                guard !Task.isCancelled else { return }
                opened()
                since = .now
                for try await _ in page.navigations {}
            } catch {}
            guard !Task.isCancelled else { return }
            closed()
            let lasted = since.map { $0.duration(to: .now) >= Self.longest } ?? false
            failures = lasted ? 1 : failures + 1
            await wait(after: failures)
        }
    }

    private func wait(after failures: Int) async {
        if !seenAgain {
            await sleep(atMost: min(Self.longest, .seconds(1 << min(failures - 1, 6))))
        }
        while !watched, !Task.isCancelled {
            await sleep(atMost: nil)
        }
        seenAgain = false
    }

    private func sleep(atMost pause: Duration?) async {
        let (wakes, waking) = AsyncStream.makeStream(of: Void.self)
        self.waking = waking
        let alarm = pause.map { pause in
            Task {
                try? await Task.sleep(for: pause)
                waking.finish()
            }
        }
        for await _ in wakes {}
        alarm?.cancel()
        self.waking = nil
    }
}
