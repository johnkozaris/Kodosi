import CoreGraphics
import Foundation
import KodosiBridge
import SwiftUI
import Synchronization
import WebKit

enum CanvasSvg {
    static func isSvg(name: String, data: Data) -> Bool {
        guard name.lowercased().hasSuffix(".svg"), !data.isEmpty else { return false }
        let prefix = data.prefix(4096)
        guard let head = String(bytes: prefix, encoding: .utf8) else { return false }
        return head.range(of: "<svg", options: .caseInsensitive) != nil
    }
}

struct CanvasSvgView: View {
    @Environment(\.onScreen) private var onScreen
    @Environment(\.theme) private var theme
    let key: String
    let frames: CanvasFrames
    let content: Data
    let name: String
    let revision: UInt64
    @State private var frame: SvgFrame?
    @State private var loads: AsyncStream<Load?>.Continuation?

    private struct Load {
        let content: Data
        let name: String
        let revision: UInt64
    }

    var body: some View {
        ZStack {
            if frame?.state == .failed(revision) {
                SessionStateCard(symbol: .warning, title: String(localized: "This did not load", bundle: .module), message: nil, working: false) {
                    Button(action: load) { Text("Try again", bundle: .module) }
                        .buttonStyle(.kodosi(.secondary))
                }
            } else if let frame {
                WebView(frame.page)
                    .webViewLinkPreviews(.disabled)
                    .webViewBackForwardNavigationGestures(.disabled)
                    .modifier(CanvasPageCover(kind: .picture, ready: frame.revision == revision))
            } else {
                CanvasLoading(kind: .picture)
            }
        }
        .task {
            let (stream, loads) = AsyncStream.makeStream(of: Load?.self, bufferingPolicy: .bufferingNewest(1))
            self.loads = loads
            load()
            for await case let next? in stream {
                guard !Task.isCancelled else { return }
                if frame?.revision == next.revision { continue }
                let frame = frame ?? SvgFrame()
                self.frame = frame
                frames.holdSnapshot(key: key) { [weak frame] in
                    await frame?.snapshot()
                }
                await frame.show(next.content, name: next.name, revision: next.revision)
            }
        }
        .onChange(of: onScreen ? revision : nil) {
            if frame?.state != .failed(revision) { load() }
        }
        .onDisappear {
            loads?.finish()
            loads = nil
            frames.releaseSnapshot(key: key)
            frame = nil
        }
    }

    private func load() {
        loads?.yield(onScreen ? Load(content: content, name: name, revision: revision) : nil)
    }
}

@MainActor
@Observable
final class SvgFrame {
    enum State: Equatable {
        case loading
        case ready(UInt64)
        case failed(UInt64)
    }

    nonisolated static let scheme = "kodosi-svg"
    nonisolated static let pagePolicy =
        "default-src 'none'; img-src kodosi-svg:; style-src 'unsafe-inline'; form-action 'none'; base-uri 'none'"
    nonisolated static let assetPolicy =
        "default-src 'none'; style-src 'unsafe-inline'; form-action 'none'; base-uri 'none'"

    @ObservationIgnored let page: WebPage
    private(set) var state = State.loading
    var revision: UInt64? {
        if case let .ready(revision) = state { return revision }
        return nil
    }

    @ObservationIgnored private let document = SvgDocument()
    @ObservationIgnored private var shown = 0

    init() {
        var configuration = WebPage.Configuration()
        configuration.websiteDataStore = .nonPersistent()
        configuration.urlSchemeHandlers[URLScheme(Self.scheme)!] = SvgSchemeHandler(document: document)
        configuration.upgradeKnownHostsToHTTPS = false
        page = WebPage(configuration: configuration, navigationDecider: SvgNavigation())
    }

    func show(_ content: Data, name: String, revision: UInt64) async {
        state = .loading
        shown += 1
        let paper = name.lowercased().hasSuffix(".ink.svg")
        let url = document.publish(content, as: shown, paperBackground: paper)
        do {
            for try await _ in page.load(URLRequest(url: url)) {}
            guard !Task.isCancelled else { return }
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

    func snapshot() async -> CGImage? {
        guard revision != nil,
              let data = try? await page.exported(as: .image(afterScreenUpdates: true))
        else { return nil }
        return await CanvasPicture.decoder.decode(data)
    }
}

private final class SvgDocument: Sendable {
    private let current = Mutex<(number: Int, html: Data, svg: Data)>((0, Data(), Data()))

    func publish(_ svg: Data, as number: Int, paperBackground: Bool) -> URL {
        let background = paperBackground ? "#faf8f3" : "transparent"
        let html = Data(
            """
            <!doctype html><meta charset="utf-8"><meta name="viewport" content="width=device-width,initial-scale=1,maximum-scale=6"><style>html,body{margin:0;width:100%;height:100%;background:\(background);display:grid;place-items:center;overflow:hidden}img{max-width:100%;max-height:100%;width:auto;height:auto;object-fit:contain;display:block}</style><img src="\(SvgFrame.scheme)://picture/\(number).svg" alt="">
            """.utf8,
        )
        current.withLock { $0 = (number, html, svg) }
        return URL(string: "\(SvgFrame.scheme)://view/\(number)")!
    }

    func reply(for url: URL) -> (mime: String, policy: String, data: Data)? {
        current.withLock { state in
            if url.host() == "view", url.path() == "/\(state.number)" {
                return ("text/html; charset=utf-8", SvgFrame.pagePolicy, state.html)
            }
            if url.host() == "picture", url.path() == "/\(state.number).svg" {
                return ("image/svg+xml", SvgFrame.assetPolicy, state.svg)
            }
            return nil
        }
    }
}

private struct SvgSchemeHandler: URLSchemeHandler {
    let document: SvgDocument

    func reply(for request: URLRequest) -> AsyncThrowingStream<URLSchemeTaskResult, any Error> {
        AsyncThrowingStream { continuation in
            guard let url = request.url, let part = document.reply(for: url),
                  let response = HTTPURLResponse(url: url, statusCode: 200, httpVersion: "HTTP/1.1", headerFields: [
                      "Content-Type": part.mime,
                      "Content-Security-Policy": part.policy,
                      "Cache-Control": "no-store",
                  ])
            else {
                continuation.finish(throwing: URLError(.resourceUnavailable))
                return
            }
            continuation.yield(.response(response))
            continuation.yield(.data(part.data))
            continuation.finish()
        }
    }
}

private struct SvgNavigation: WebPage.NavigationDeciding {
    func decidePolicy(for action: WebPage.NavigationAction, preferences: inout WebPage.NavigationPreferences) async -> WKNavigationActionPolicy {
        preferences.allowsContentJavaScript = false
        guard let url = action.request.url else { return .cancel }
        if url.scheme == SvgFrame.scheme || url.absoluteString == "about:blank" {
            return action.shouldPerformDownload ? .cancel : .allow
        }
        return .cancel
    }
}
