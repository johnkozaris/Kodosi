#if os(macOS)
    import AppKit
#else
    import UIKit
#endif
import KodosiBridge
import SwiftUI
import WebKit

@MainActor
@Observable
final class NotesPage {
    nonisolated static let scheme = "kodosi-notes"

    private enum Call {
        case deliver(String)
        case show
        case cancelPen
        case hide
        case finish
        case reopen
        case restyle([String: String])
        case rescale(Double)
        case targets([NotesTarget])
    }

    #if os(macOS)
        private static let desktop = true
    #else
        private static let desktop = false
    #endif

    private static let boot = """
    window.notesHost = window.notesView.hosted(
      {
        theme, language, scale,
        targets: JSON.parse(targetsJson),
        ready: () => webkit.messageHandlers.ready.postMessage(true),
        close: desktop ? undefined : () => webkit.messageHandlers.close.postMessage(true),
        copy: (text) => webkit.messageHandlers.copy.postMessage(text),
        send: (targetId, payload) => webkit.messageHandlers.send.postMessage(JSON.stringify({ targetId, payload })),
        newSession: canStart ? () => webkit.messageHandlers.newSession.postMessage(true) : undefined,
        share: (payload) => webkit.messageHandlers.share.postMessage(JSON.stringify(payload)),
        pickFile: desktop ? () => webkit.messageHandlers.pickFile.postMessage(true).then(JSON.parse) : undefined,
        readClipboardImage: desktop ? () => webkit.messageHandlers.readClipboardImage.postMessage(true).then(JSON.parse) : undefined,
        importMarkdown: desktop ? () => webkit.messageHandlers.importMarkdown.postMessage(true).then(JSON.parse) : undefined,
        saveFile: (file) => webkit.messageHandlers.saveFile.postMessage(JSON.stringify(file)),
        showFile: desktop ? (path) => webkit.messageHandlers.showFile.postMessage(path) : undefined,
        openUrl: (url) => webkit.messageHandlers.openUrl.postMessage(url),
      },
      (frame) => webkit.messageHandlers.notes.postMessage(frame),
    );
    """

    @ObservationIgnored let page: WebPage
    @ObservationIgnored private let messages: NotesMessages
    @ObservationIgnored private let scripts: WKUserContentController
    @ObservationIgnored private let pause = ReloadPause()
    @ObservationIgnored private var look: [String: String]
    @ObservationIgnored private var scale: Double
    @ObservationIgnored private var currentTargets: [NotesTarget]
    @ObservationIgnored private var calls: AsyncStream<Call>.Continuation?
    @ObservationIgnored private var tasks: [Task<Void, Never>] = []
    @ObservationIgnored private var booted = false
    private(set) var ready = false

    init(
        look: [String: String],
        scale: Double,
        targets: [NotesTarget],
        post: @escaping (String) -> Void,
        close: @escaping () -> Void,
        actions: NotesActions,
    ) {
        self.look = look
        self.scale = scale
        currentTargets = targets
        messages = NotesMessages(actions: actions)
        var configuration = WebPage.Configuration()
        configuration.websiteDataStore = .nonPersistent()
        configuration.urlSchemeHandlers[URLScheme(Self.scheme)!] = ViewBundleHandler(folder: "NotesViews")
        configuration.upgradeKnownHostsToHTTPS = false
        scripts = configuration.userContentController
        for name in NotesMessages.names {
            scripts.add(messages, contentWorld: .page, name: name)
        }
        for name in NotesMessages.requests {
            scripts.addScriptMessageHandler(messages, contentWorld: .page, name: name)
        }
        page = WebPage(configuration: configuration, navigationDecider: NotesNavigation())
        let (stream, calls) = AsyncStream.makeStream(of: Call.self)
        self.calls = calls
        messages.frame = post
        messages.close = close
        messages.ready = { [weak self] in self?.ready = true }
        messages.onSaveFile = { [weak self] file in
            self?.presentFileSaver(file)
        }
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

    func updateHandlers(_ actions: NotesActions) {
        messages.actions = actions
    }

    func deliver(_ frame: String) {
        ask(.deliver(frame))
    }

    func watch(_ watched: Bool) {
        guard messages.finished == nil, calls != nil, pause.watched != watched else { return }
        pause.watch(watched)
        ask(watched ? .show : .hide)
    }

    func reopen() {
        if pause.watched {
            ask(.reopen)
        }
    }

    func cancelPen() {
        if pause.watched { ask(.cancelPen) }
    }

    func restyle(_ look: [String: String]) {
        guard look != self.look else { return }
        self.look = look
        ask(.restyle(look))
    }

    func rescale(_ scale: Double) {
        guard scale != self.scale else { return }
        self.scale = scale
        ask(.rescale(scale))
    }

    func setTargets(_ targets: [NotesTarget]) {
        guard targets != currentTargets else { return }
        currentTargets = targets
        ask(.targets(targets))
    }

    func finish(_ done: @escaping () -> Void) {
        guard booted, calls != nil else {
            done()
            return
        }
        watch(false)
        messages.finished = done
        ask(.finish)
        tasks.append(Task { [weak self] in
            guard await (try? Task.sleep(for: .seconds(2))) != nil else { return }
            self?.messages.finished?()
        })
    }

    func close() {
        messages.stopped = true
        messages.finished = nil
        scripts.removeAllScriptMessageHandlers()
        tasks.forEach { $0.cancel() }
        tasks = []
        calls?.finish()
        calls = nil
    }

    private func ask(_ call: Call) {
        if booted {
            calls?.yield(call)
        }
    }

    private func encodeJSON(_ value: some Encodable) -> String {
        guard let data = try? JSONEncoder().encode(value) else { return "[]" }
        return String(decoding: data, as: UTF8.self)
    }

    private func make(_ call: Call) async {
        switch call {
        case let .deliver(frame):
            _ = try? await page.callJavaScript("notesHost.deliver(frame)", arguments: ["frame": frame], contentWorld: .page)
        case .show:
            _ = try? await page.callJavaScript("notesHost.show()", contentWorld: .page)
        case .cancelPen:
            _ = try? await page.callJavaScript("notesHost.pen.cancel()", contentWorld: .page)
        case .hide:
            _ = try? await page.callJavaScript("notesHost.hide()", contentWorld: .page)
        case .finish:
            _ = try? await page.callJavaScript(
                "notesHost.afterSaves(() => webkit.messageHandlers.finished.postMessage(true))",
                contentWorld: .page,
            )
        case .reopen:
            _ = try? await page.callJavaScript("notesHost.reopen()", contentWorld: .page)
        case let .restyle(look):
            _ = try? await page.callJavaScript("notesHost.restyle(look)", arguments: ["look": look], contentWorld: .page)
        case let .rescale(scale):
            _ = try? await page.callJavaScript("notesHost.rescale(scale)", arguments: ["scale": scale], contentWorld: .page)
        case let .targets(targets):
            let json = encodeJSON(targets)
            _ = try? await page.callJavaScript(
                "notesHost.setTargets(JSON.parse(targetsJson))",
                arguments: ["targetsJson": json],
                contentWorld: .page,
            )
        }
    }

    private func presentFileSaver(_ file: NotesFilePayload) {
        guard let bytes = Data(base64Encoded: file.data) else { return }
        #if os(macOS)
            let panel = NSSavePanel()
            panel.nameFieldStringValue = file.name
            panel.begin { response in
                guard response == .OK, let url = panel.url else { return }
                do { try bytes.write(to: url, options: .atomic) }
                catch { NSAlert(error: error).runModal() }
            }
        #else
            let safeName = URL(fileURLWithPath: file.name).lastPathComponent
            if let target = try? FileCopy.stage(named: safeName.isEmpty ? "note.md" : safeName, write: { try $0.write(contentsOf: bytes) }) {
                NotesView.share(target)
            }
        #endif
    }

    private func stayOpen() async {
        await pause.keepOpen(page, scheme: Self.scheme) {
            _ = try await page.callJavaScript(
                Self.boot,
                arguments: [
                    "theme": look,
                    "language": AppLanguage.current,
                    "scale": scale,
                    "desktop": Self.desktop,
                    "canStart": messages.actions.newSession != nil,
                    "targetsJson": encodeJSON(currentTargets),
                ],
                contentWorld: .page,
            )
        } opened: {
            booted = true
            if pause.watched {
                calls?.yield(.show)
            }
        } closed: {
            booted = false
            ready = false
        }
    }
}

private struct NotesNavigation: WebPage.NavigationDeciding {
    func decidePolicy(for action: WebPage.NavigationAction, preferences _: inout WebPage.NavigationPreferences) async -> WKNavigationActionPolicy {
        action.request.url?.scheme == NotesPage.scheme ? .allow : .cancel
    }
}
