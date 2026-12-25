#if os(macOS)
    import AppKit
#else
    import UIKit
#endif
import KodosiBridge
import KodosiLinks
import SwiftUI
import Synchronization
import WebKit

public struct CanvasAsk {
    public let title: String
    public let agent: AgentKind?
    public let send: (String?) -> Void

    public init(title: String, agent: AgentKind?, send: @escaping (String?) -> Void) {
        self.title = title
        self.agent = agent
        self.send = send
    }
}

public struct CanvasPageView: View {
    @Environment(\.openURL) private var openURL
    @Environment(\.onScreen) private var onScreen
    @Environment(\.theme) private var theme
    let key: String
    let frames: CanvasFrames
    let content: Data?
    let revision: UInt64
    let otherComputer: String?
    let ask: CanvasAsk?
    @State private var frame: CanvasFrame?
    @State private var loads: AsyncStream<Load?>.Continuation?

    private struct Load {
        let content: Data
        let revision: UInt64
    }

    public init(key: String, frames: CanvasFrames, content: Data?, revision: UInt64, otherComputer: String?, ask: CanvasAsk? = nil) {
        self.key = key
        self.frames = frames
        self.content = content
        self.revision = revision
        self.otherComputer = otherComputer
        self.ask = ask
    }

    public var body: some View {
        ZStack {
            if frame?.state == .failed(revision), content != nil {
                SessionStateCard(symbol: .warning, title: String(localized: "This did not load", bundle: .module), message: nil, working: false) {
                    Button(action: load) { Text("Try again", bundle: .module) }
                        .buttonStyle(.kodosi(.secondary))
                        .accessibilityIdentifier("canvas.page.retry")
                }
            } else if let frame {
                WebView(frame.page)
                    .webViewLinkPreviews(.disabled)
                    .webViewBackForwardNavigationGestures(.disabled)
                    .overlay { selectionKey(frame) }
                    .modifier(CanvasPageCover(kind: .page, ready: content != nil && frame.revision == revision))
            } else {
                CanvasLoading(kind: .page)
            }
        }
        .task {
            // Cancelling a WebPage navigation can stop its successor. Finish one at a time;
            // keep only the newest pending revision, or none when the page is hidden.
            let (stream, loads) = AsyncStream.makeStream(of: Load?.self, bufferingPolicy: .bufferingNewest(1))
            self.loads = loads
            load()
            for await case let next? in stream {
                guard !Task.isCancelled else { return }
                if frame?.revision == next.revision { continue }
                let frame = frame ?? CanvasFrame()
                self.frame = frame
                frames.hold(frame, for: key)
                frame.links.open = openURL
                frame.links.otherComputer = otherComputer
                await frame.show(next.content, revision: next.revision)
            }
        }
        .onChange(of: onScreen && content != nil ? revision : nil) {
            if frame?.state != .failed(revision) { load() }
        }
        .onDisappear {
            loads?.finish()
            loads = nil
            if let frame {
                frames.release(frame, for: key)
            }
            frame = nil
        }
    }

    private func load() {
        loads?.yield(onScreen ? content.map { Load(content: $0, revision: revision) } : nil)
    }

    private func selectionKey(_ frame: CanvasFrame) -> some View {
        GeometryReader { geometry in
            if let ask, let selection = frame.selection {
                AskKey(ask: ask) {
                    ask.send(selection.words)
                    frame.clearSelection()
                }
                .fixedSize()
                .position(x: min(max(selection.rect.midX, 130), max(130, geometry.size.width - 130)), y: Self.place(of: selection.rect))
                .transition(.scale(scale: 0.92, anchor: .bottom).combined(with: .opacity))
            }
        }
        .animation(theme.motion.snappy, value: frame.selection)
    }

    private static func place(of words: CGRect) -> CGFloat {
        #if os(iOS)
            words.maxY + 26
        #else
            max(18, words.minY - 20)
        #endif
    }
}

struct CanvasPageCover: ViewModifier {
    @Environment(\.theme) private var theme
    let kind: CanvasItem.Kind
    let ready: Bool

    func body(content: Content) -> some View {
        content
            .frame(maxWidth: .infinity, maxHeight: .infinity)
            .allowsHitTesting(ready)
            .accessibilityHidden(!ready)
            .overlay {
                ZStack {
                    if !ready {
                        CanvasLoading(kind: kind).background(theme.colors.sheet)
                            .transition(.asymmetric(insertion: .identity, removal: .opacity))
                    }
                }
                .animation(ready ? theme.motion.fade : nil, value: ready)
            }
    }
}

private struct AskKey: View {
    @Environment(\.theme) private var theme
    let ask: CanvasAsk
    let action: () -> Void

    var body: some View {
        Button(action: action) {
            HStack(spacing: 7) {
                if let agent = ask.agent {
                    AgentMark(kind: agent, size: 16)
                } else {
                    DosiFace(mood: .resting, size: 16)
                }
                Text(ask.title).appTextStyle(.footnote).fontWeight(.semibold).foregroundStyle(theme.colors.accentStrong)
            }
            .padding(.leading, 6).padding(.trailing, 12).frame(height: 30)
            .raisedCapsule(fill: theme.colors.lifted, elevation: .lifted)
            .contentShape(Capsule())
        }
        .buttonStyle(PressScaleStyle())
        .accessibilityIdentifier("canvas.page.ask")
    }
}

public struct CanvasSelection: Equatable, Sendable {
    public let words: String
    public let rect: CGRect
}

@MainActor
public final class CanvasFrames {
    private var frames: [String: CanvasFrame] = [:]
    private var snapshots: [String: @MainActor () async -> CGImage?] = [:]

    public init() {}

    fileprivate func hold(_ frame: CanvasFrame, for key: String) {
        frames[key] = frame
    }

    fileprivate func release(_ frame: CanvasFrame, for key: String) {
        if frames[key] === frame {
            frames.removeValue(forKey: key)
        }
    }

    func holdSnapshot(key: String, capture: @escaping @MainActor () async -> CGImage?) {
        snapshots[key] = capture
    }

    func releaseSnapshot(key: String) {
        snapshots.removeValue(forKey: key)
    }

    public func selectedWords(of key: String) async -> String? {
        await frames[key]?.selectedWords()
    }

    public func snapshot(of key: String) async -> CGImage? {
        if let capture = snapshots[key] {
            return await capture()
        }
        return await frames[key]?.snapshot()
    }
}

@MainActor
@Observable
final class CanvasFrame {
    enum State: Equatable {
        case loading
        case ready(UInt64)
        case failed(UInt64)
    }

    nonisolated static let scheme = "kodosi-canvas"
    nonisolated static let policy = "default-src 'none'; script-src 'unsafe-inline'; style-src 'unsafe-inline'; img-src data: blob:; "
        + "font-src data:; media-src data: blob:; form-action 'none'; base-uri 'none'"
    nonisolated static let world = "kodosi"
    /// Tells which words are selected and where, from a world of its own. Every app runs the one script of
    /// clients/assets/canvas behind its own `tellSelection`.
    nonisolated static let watch = "var tellSelection = (selection) => webkit.messageHandlers.selection.postMessage(selection);\n"
        + (Bundle.main.url(forResource: "selection", withExtension: "js", subdirectory: "canvas")
            .flatMap { try? String(contentsOf: $0, encoding: .utf8) } ?? "")

    @ObservationIgnored let page: WebPage
    @ObservationIgnored let links = CanvasLinks()
    private(set) var selection: CanvasSelection?
    private(set) var state = State.loading
    var revision: UInt64? {
        if case let .ready(revision) = state { return revision }
        return nil
    }

    @ObservationIgnored private let document = CanvasDocument()
    @ObservationIgnored private let watcher = SelectionWatcher()
    @ObservationIgnored private let scripts: WKUserContentController
    @ObservationIgnored private var shown = 0
    @ObservationIgnored private var place: [Double]?

    init() {
        var configuration = WebPage.Configuration()
        configuration.websiteDataStore = .nonPersistent()
        configuration.urlSchemeHandlers[URLScheme(Self.scheme)!] = CanvasSchemeHandler(document: document)
        configuration.upgradeKnownHostsToHTTPS = false
        let world = WKContentWorld.world(name: Self.world)
        scripts = configuration.userContentController
        scripts.addUserScript(WKUserScript(source: Self.watch, injectionTime: .atDocumentEnd, forMainFrameOnly: true, in: world))
        scripts.add(watcher, contentWorld: world, name: "selection")
        links.watch(scripts)
        page = WebPage(configuration: configuration, navigationDecider: CanvasNavigation(links: links))
        watcher.seen = { [weak self] selection in
            if self?.selection != selection {
                self?.selection = selection
            }
        }
    }

    isolated deinit {
        scripts.removeAllScriptMessageHandlers()
    }

    func show(_ content: Data, revision: UInt64) async {
        let remembersPlace = self.revision != nil
        state = .loading
        if remembersPlace {
            place = try? await page.callJavaScript(
                "return [scrollX, scrollY, innerHeight + scrollY >= document.documentElement.scrollHeight - 8 ? 1 : 0]",
                contentWorld: .defaultClient,
            ) as? [Double]
            guard !Task.isCancelled else { return }
        }
        selection = nil
        shown += 1
        let url = document.publish(content, as: shown)
        do {
            for try await _ in page.load(URLRequest(url: url)) {}
            guard !Task.isCancelled else { return }
            if let place, place.count == 3 {
                let end = place[2] > 0 ? "document.documentElement.scrollHeight" : "y"
                _ = try? await page.callJavaScript("scrollTo(x, \(end))", arguments: ["x": place[0], "y": place[1]], contentWorld: .defaultClient)
            }
            if shown > 1 {
                try await page.waitForCanvasDrawing()
            }
            guard !Task.isCancelled else { return }
            state = .ready(revision)
        } catch {
            guard !Task.isCancelled else { return }
            state = .failed(revision)
        }
    }

    func selectedWords() async -> String? {
        guard revision != nil else { return nil }
        return try? await page.callJavaScript("return getSelection().toString()", contentWorld: .defaultClient) as? String
    }

    func clearSelection() {
        selection = nil
        Task { _ = try? await page.callJavaScript("getSelection().removeAllRanges()", contentWorld: .defaultClient) }
    }

    func snapshot() async -> CGImage? {
        guard revision != nil,
              let data = try? await page.exported(as: .image(afterScreenUpdates: true))
        else { return nil }
        return await CanvasPicture.decoder.decode(data)
    }
}

extension WebPage {
    func waitForCanvasDrawing() async throws {
        _ = try await exported(as: .image(region: .rect(CGRect(x: 0, y: 0, width: 1, height: 1)),
                                          snapshotWidth: 1, afterScreenUpdates: true))
    }
}

@MainActor
private final class SelectionWatcher: NSObject, WKScriptMessageHandler {
    var seen: (CanvasSelection?) -> Void = { _ in }

    func userContentController(_: WKUserContentController, didReceive message: WKScriptMessage) {
        guard let body = message.body as? [String: Any] else { return }
        let words = body["words"] as? String ?? ""
        guard !words.isEmpty, let rect = body["rect"] as? [String: Any],
              let x = (rect["x"] as? NSNumber)?.doubleValue, let y = (rect["y"] as? NSNumber)?.doubleValue,
              let width = (rect["width"] as? NSNumber)?.doubleValue, let height = (rect["height"] as? NSNumber)?.doubleValue
        else {
            seen(nil)
            return
        }
        seen(CanvasSelection(words: words, rect: CGRect(x: x, y: y, width: width, height: height)))
    }
}

/// Navigation delegates see script clicks as user clicks, so links need a trusted gesture.
@MainActor
final class CanvasLinks: NSObject, WKScriptMessageHandler {
    private static let gestures = """
    (() => {
      if (window === top) {
        webkit.messageHandlers.gesture.postMessage(false);
      }
      const seen = (event) => {
        if (event.isTrusted && !(event.type === "keydown" && event.key === "Escape")) {
          webkit.messageHandlers.gesture.postMessage(true);
        }
      };
      for (const type of ["keydown", "mousedown", "pointerup", "click"]) {
        addEventListener(type, seen, true);
      }
    })();
    """
    private static let gestureLasts = Duration.seconds(5)

    var open = OpenURLAction { _ in .discarded }
    var otherComputer: String?
    var decide: (String, String?) -> ClickedLink = { ClickedLink($0, otherComputer: $1) }
    var review: (ClickedLink) -> Void = { link in
        link.reviewInKeyWindow(from: .canvas)
    }

    private var gesture: ContinuousClock.Instant?

    func watch(_ controller: WKUserContentController) {
        let world = WKContentWorld.world(name: CanvasFrame.world)
        controller.addUserScript(WKUserScript(source: Self.gestures, injectionTime: .atDocumentStart, forMainFrameOnly: false, in: world))
        controller.add(self, contentWorld: world, name: "gesture")
    }

    func userContentController(_: WKUserContentController, didReceive message: WKScriptMessage) {
        gesture = message.body as? Bool == true ? .now : nil
    }

    func follow(_ url: URL) {
        guard let gesture, gesture.duration(to: .now) < Self.gestureLasts else { return }
        self.gesture = nil
        let link = decide(url.absoluteString, otherComputer)
        switch link.decision {
        case let .open(target):
            open(target)
        case .ask, .refuse:
            review(link)
        }
    }
}

final class CanvasDocument: Sendable {
    private let current = Mutex<(number: Int, content: Data)>((0, Data()))

    func publish(_ content: Data, as number: Int) -> URL {
        current.withLock { $0 = (number, content) }
        return URL(string: "\(CanvasFrame.scheme)://page/\(number)")!
    }

    func content(for url: URL) -> Data? {
        current.withLock { url.host() == "page" && url.path() == "/\($0.number)" ? $0.content : nil }
    }
}

struct CanvasSchemeHandler: URLSchemeHandler {
    let document: CanvasDocument

    func reply(for request: URLRequest) -> AsyncThrowingStream<URLSchemeTaskResult, any Error> {
        AsyncThrowingStream { continuation in
            guard let url = request.url, let content = document.content(for: url),
                  let response = HTTPURLResponse(url: url, statusCode: 200, httpVersion: "HTTP/1.1", headerFields: [
                      "Content-Type": "text/html; charset=utf-8",
                      "Content-Security-Policy": CanvasFrame.policy,
                      "Cache-Control": "no-store",
                  ])
            else {
                continuation.finish(throwing: URLError(.resourceUnavailable))
                return
            }
            continuation.yield(.response(response))
            continuation.yield(.data(content))
            continuation.finish()
        }
    }
}

struct CanvasNavigation: WebPage.NavigationDeciding {
    let links: CanvasLinks

    func decidePolicy(for action: WebPage.NavigationAction, preferences _: inout WebPage.NavigationPreferences) async -> WKNavigationActionPolicy {
        guard let url = action.request.url else { return .cancel }
        if url.scheme == CanvasFrame.scheme || url.absoluteString == "about:blank" || url.absoluteString == "about:srcdoc" {
            return action.shouldPerformDownload ? .cancel : .allow
        }
        if action.navigationType == .linkActivated {
            links.follow(url)
        }
        return .cancel
    }
}
