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

struct CanvasPageView: View {
    @Environment(\.onScreen) private var onScreen
    @Environment(\.theme) private var theme
    let thing: MarkedThing
    let frames: CanvasFrames
    let content: Data?
    let revision: UInt64
    let links: SessionLinks
    let ask: CanvasAsk?
    @State private var frame: CanvasFrame?
    @State private var loads: AsyncStream<Load?>.Continuation?

    private struct Load {
        let content: Data
        let revision: UInt64
    }

    private var key: String {
        thing.shown.key
    }

    /// A page that people draw on waits with its next version.
    private var reads: Bool {
        onScreen && !thing.pages.isOpen(key, in: thing.session.id)
    }

    var body: some View {
        ZStack {
            if frame?.state == .failed(revision), content != nil {
                CanvasFailure(retry: load)
            } else if let frame {
                WebView(frame.page)
                    .webViewLinkPreviews(.disabled)
                    .webViewBackForwardNavigationGestures(.disabled)
                    .overlay { selectionKey(frame) }
                    .modifier(CanvasPageCover(kind: .page, ready: content != nil && frame.revision == revision))
                    .marked(thing, by: frame, ready: frame.revision != nil, typing: frame.typing.on)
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
                frame.links.open = { links.follow($0, from: .canvas) }
                await frame.show(next.content, revision: next.revision)
            }
        }
        .onChange(of: reads && content != nil ? revision : nil) {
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
        loads?.yield(reads ? content.map { Load(content: $0, revision: revision) } : nil)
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

    public init() {}

    fileprivate func hold(_ frame: CanvasFrame, for key: String) {
        frames[key] = frame
    }

    fileprivate func release(_ frame: CanvasFrame, for key: String) {
        if frames[key] === frame {
            frames.removeValue(forKey: key)
        }
    }

    public func selectedWords(of key: String) async -> String? {
        await frames[key]?.selectedWords()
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
        + script("selection")
    /// Moves the page for those who draw on pictures of it, as `kodosiPage`.
    nonisolated static let mover = script("still")

    nonisolated static func script(_ name: String) -> String {
        Bundle.main.url(forResource: name, withExtension: "js", subdirectory: "canvas")
            .flatMap { try? String(contentsOf: $0, encoding: .utf8) } ?? ""
    }

    @ObservationIgnored let page: WebPage
    @ObservationIgnored let links = CanvasLinks()
    let typing = PageTyping()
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
    /// The version that people draw on, and where it lies in the view.
    @ObservationIgnored private var marked: (revision: UInt64, view: CGRect)?

    init() {
        var configuration = WebPage.Configuration()
        configuration.websiteDataStore = .nonPersistent()
        configuration.urlSchemeHandlers[URLScheme(Self.scheme)!] = CanvasSchemeHandler(document: document)
        configuration.upgradeKnownHostsToHTTPS = false
        let world = WKContentWorld.world(name: Self.world)
        scripts = configuration.userContentController
        for source in [Self.watch, Self.mover] {
            scripts.addUserScript(WKUserScript(source: source, injectionTime: .atDocumentEnd, forMainFrameOnly: true, in: world))
        }
        scripts.add(watcher, contentWorld: world, name: "selection")
        links.watch(scripts)
        typing.watch(scripts)
        page = WebPage(configuration: configuration, navigationDecider: CanvasNavigation(links: links) {
            $0.scheme == Self.scheme || $0.absoluteString == "about:blank" || $0.absoluteString == "about:srcdoc"
        })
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
}

extension CanvasFrame: MarksCamera {
    func see(from left: CGFloat) async throws -> (place: MarkedPlace, still: CanvasStill) {
        let place = try await move("place()") as? [String: Any]
        guard let revision, let top = place?["top"] as? Double, let width = place?["width"] as? Double, let height = place?["height"] as? Double,
              let scale = place?["scale"] as? Double, let whole = place?["whole"] as? Double
        else { throw CanvasError.unreadable }
        // On a phone the view goes on below the page and beside it.
        let view = CGRect(x: left, y: 0, width: width * scale, height: height * scale)
        marked = (revision, view)
        let still = try await CanvasStill(data: page.still(of: view), top: top, over: place?["over"] as? [[Double]] ?? [])
        return (MarkedPlace(shows: .revision(revision), size: CGSize(width: width, height: height), whole: whole), still)
    }

    func part(_ line: Double) async -> CanvasStill? {
        guard let marked, revision == marked.revision, let top = try? await move("show(line)", ["line": line]) as? Double,
              let data = try? await page.still(of: marked.view) else { return nil }
        return CanvasStill(data: data, top: top)
    }

    func rest(_ line: Double?) async {
        _ = if let line { try? await move("rest(line)", ["line": line]) } else { try? await move("rest()") }
    }

    private func move(_ way: String, _ values: [String: Any] = [:]) async throws -> Any? {
        try await page.callJavaScript("return kodosiPage.\(way)", arguments: values, contentWorld: .world(name: Self.world))
    }
}

extension WebPage {
    /// What a part of the view shows now, as a PNG.
    func still(of part: CGRect) async throws -> Data {
        try await exported(as: .image(region: .rect(part), afterScreenUpdates: true))
    }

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
          const link = event.composedPath().find(node => node.matches?.("a[href],area[href]"));
          webkit.messageHandlers.gesture.postMessage(link ? new URL(link.getAttribute("href"), document.baseURI).href : "");
        }
      };
      for (const type of ["keydown", "mousedown", "pointerup", "click"]) {
        addEventListener(type, seen, true);
      }
    })();
    """
    private static let gestureLasts = Duration.seconds(5)

    var open: (String) -> Void = { _ in }

    private var gesture: (source: URL, destination: String, at: ContinuousClock.Instant)?

    func watch(_ controller: WKUserContentController) {
        let world = WKContentWorld.world(name: CanvasFrame.world)
        controller.addUserScript(WKUserScript(source: Self.gestures, injectionTime: .atDocumentStart, forMainFrameOnly: false, in: world))
        controller.add(self, contentWorld: world, name: "gesture")
    }

    func userContentController(_: WKUserContentController, didReceive message: WKScriptMessage) {
        guard let source = message.frameInfo.request.url, let destination = message.body as? String else {
            gesture = nil
            return
        }
        gesture = (source, destination, .now)
    }

    func follow(_ action: WebPage.NavigationAction) {
        // Buttons and document editors can create their own links. A click on a
        // specific anchor, though, can only open that destination from that page.
        guard action.navigationType == .linkActivated, let url = action.request.url,
              let gesture, gesture.source == action.source.request.url,
              gesture.destination.isEmpty || gesture.destination == url.absoluteString,
              gesture.at.duration(to: .now) < Self.gestureLasts else { return }
        self.gesture = nil
        open(url.absoluteString)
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

/// A page of a canvas stays with its own content. Everything else goes through the question for links.
struct CanvasNavigation: WebPage.NavigationDeciding {
    let links: CanvasLinks?
    let owns: (URL) -> Bool

    func decidePolicy(for action: WebPage.NavigationAction, preferences _: inout WebPage.NavigationPreferences) async -> WKNavigationActionPolicy {
        guard let url = action.request.url else { return .cancel }
        if owns(url) { return action.shouldPerformDownload ? .cancel : .allow }
        links?.follow(action)
        return .cancel
    }
}
