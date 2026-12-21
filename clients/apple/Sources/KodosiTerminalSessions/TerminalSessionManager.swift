import Foundation
import KodosiBridge
import KodosiKit
import KodosiTerminal
import Observation
import os

@MainActor
public final class ManagedTerminalSession {
    public let renderer: TerminalRendererSession
    public let reflow = TerminalReflow()
    public let token: TerminalConnectionToken
    let resizeDelivery = ResizeDeliveryState()
    public let runtimeIncarnationId: String
    var pendingResize: Task<Void, Never>?
    let controls = RuntimeEventInbox(maximumBytes: 4 * 1024 * 1024, maximumCount: 64)
    var controlTask: Task<Void, Never>?

    init(
        renderer: TerminalRendererSession,
        token: TerminalConnectionToken,
        runtimeIncarnationId: String,
    ) {
        self.renderer = renderer
        self.token = token
        self.runtimeIncarnationId = runtimeIncarnationId
    }
}

public enum TerminalRenderState: Equatable, Sendable {
    case connecting
    case rendered
    case closed(String?)
    case failed(String)
}

@MainActor
@Observable
public final class TerminalSessionManager {
    public typealias Disconnect = @MainActor (
        _ sessionId: String,
        _ subscriptionId: String,
        _ subscriptionGeneration: UInt64,
    ) -> Void

    private var inputErrorsBySession: [String: String] = [:]
    private var filesBySession: [String: TerminalFile] = [:]
    var renderStateBySession: [String: TerminalRenderState] = [:]
    var resizeNotesBySession: [String: String] = [:]
    private struct Entry {
        let incarnation: String
        let canResize: Bool
        let look: TerminalLook
    }

    @ObservationIgnored private var catalog: [String: Entry] = [:]

    let runtimeHandle: RuntimeHandle
    private let commandSink: CommandSink
    private let style: @MainActor (TerminalLook) -> TerminalStyle
    let beep: @MainActor () -> Void
    let onFocusResult: @MainActor (String, String, String, Bool) -> Void
    private let disconnectTerminal: Disconnect
    @ObservationIgnored var sessions: [String: ManagedTerminalSession] = [:]

    public init(
        runtimeHandle: RuntimeHandle,
        commandSink: CommandSink,
        style: @escaping @MainActor (TerminalLook) -> TerminalStyle,
        disconnectTerminal: Disconnect? = nil,
        beep: @escaping @MainActor () -> Void = {},
        onFocusResult: @escaping @MainActor (String, String, String, Bool) -> Void = { _, _, _, _ in },
    ) {
        self.runtimeHandle = runtimeHandle
        self.commandSink = commandSink
        self.style = style
        self.disconnectTerminal = disconnectTerminal ?? { sessionId, subscriptionId, subscriptionGeneration in
            runtimeHandle.disconnectTerminal(
                sessionId: sessionId,
                subscriptionId: subscriptionId,
                subscriptionGeneration: subscriptionGeneration,
            )
        }
        self.beep = beep
        self.onFocusResult = onFocusResult
    }

    public func restyle() {
        for (sessionId, managed) in sessions {
            managed.renderer.setStyle(style(look(of: sessionId)))
        }
    }

    private func look(of sessionId: String) -> TerminalLook {
        catalog[sessionId]?.look ?? .dark
    }

    public func session(for sessionId: String) -> ManagedTerminalSession {
        if let existing = sessions[sessionId] {
            return existing
        }
        return replaceSession(sessionId: sessionId)
    }

    public func reconcile(with sessions: [RuntimeSession]) {
        let previous = catalog
        catalog = Dictionary(uniqueKeysWithValues: sessions.lazy.filter { $0.connectionState != .blocked }.map {
            ($0.id, Entry(incarnation: $0.incarnationId, canResize: $0.canControl, look: $0.terminalLook))
        })
        for (id, managed) in self.sessions {
            guard let entry = catalog[id], entry.incarnation == managed.runtimeIncarnationId else {
                releaseSession(for: id)
                continue
            }
            guard managed.token.isActive else {
                _ = replaceSession(sessionId: id)
                continue
            }
            if entry.look != previous[id]?.look {
                managed.renderer.setStyle(style(entry.look))
            }
            if entry.canResize != previous[id]?.canResize {
                managed.pendingResize?.cancel()
                managed.reflow.cancel()
                managed.resizeDelivery.reset()
                if entry.canResize, let viewport = managed.renderer.currentViewport {
                    resizeViewport(viewport, sessionId: id, surfaceGeneration: managed.renderer.nativeSurfaceGeneration)
                }
            }
        }
    }

    public func releaseInput(for sessionId: String, by view: UUID) {
        sessions[sessionId]?.token.setInputAllowed(false, by: view)
    }

    private func replaceSession(sessionId: String) -> ManagedTerminalSession {
        disconnect(sessionId)
        let managed = createSession(sessionId: sessionId)
        sessions[sessionId] = managed
        return managed
    }

    public func releaseSession(for sessionId: String) {
        disconnect(sessionId)
        inputErrorsBySession.removeValue(forKey: sessionId)
        filesBySession.removeValue(forKey: sessionId)
        renderStateBySession.removeValue(forKey: sessionId)
    }

    private func disconnect(_ sessionId: String) {
        resizeNotesBySession.removeValue(forKey: sessionId)
        guard let existing = sessions.removeValue(forKey: sessionId) else { return }
        existing.token.deactivate()
        existing.renderer.releaseLeftView()
        existing.pendingResize?.cancel()
        existing.reflow.cancel()
        existing.controls.close()
        existing.controlTask?.cancel()
        existing.resizeDelivery.reset()
        disconnectTerminal(
            sessionId,
            existing.token.subscriptionId,
            existing.token.subscriptionGeneration,
        )
    }

    private func createSession(sessionId: String) -> ManagedTerminalSession {
        Logger.terminal.info("Creating terminal session for \(sessionId)")
        let token = TerminalConnectionToken()
        let runtimeIncarnationId = catalog[sessionId]?.incarnation ?? ""
        let inputFailure: @Sendable (TerminalInputFailure) -> Void = { [weak self, token] failure in
            guard token.isActive else { return }
            Task { @MainActor [weak self, token] in
                guard token.isActive else { return }
                self?.recordInputFailure(failure, sessionId: sessionId)
            }
        }
        let writer = TerminalWriteContext(
            sessionId: sessionId,
            runtimeHandle: runtimeHandle,
            token: token,
            runtimeIncarnationId: runtimeIncarnationId,
            onFailure: inputFailure,
        )

        let renderer = TerminalRendererSession(
            allowsInput: { token.canSendInput },
            write: writer.send,
            resize: { [weak self, token] viewport, surfaceGeneration in
                Task { @MainActor [weak self, token] in
                    guard token.isActive else { return }
                    self?.resizeViewport(viewport, sessionId: sessionId, surfaceGeneration: surfaceGeneration)
                }
            },
            onSurfaceAttached: { [weak self, token] in
                self?.surfaceAttached(sessionId: sessionId, token: token)
            },
        )

        #if os(macOS)
            renderer.onLeftViewEvicted = { [weak self, token] in
                Task { @MainActor [weak self, token] in
                    guard let self,
                          token.isActive,
                          let managed = sessions[sessionId],
                          managed.token === token,
                          !managed.renderer.hasLiveView
                    else { return }
                    releaseSession(for: sessionId)
                }
            }
        #endif
        renderer.pasteFiles = { [weak self, token] files in
            guard token.isActive else { return }
            self?.pasteFiles(files, sessionId: sessionId)
        }
        renderer.pastePicture = { [weak self, token] picture in
            guard token.isActive else { return }
            self?.pastePicture(picture, sessionId: sessionId)
        }
        renderer.setStyle(style(look(of: sessionId)))
        renderStateBySession[sessionId] = .connecting

        return ManagedTerminalSession(
            renderer: renderer,
            token: token,
            runtimeIncarnationId: runtimeIncarnationId,
        )
    }

    func noteCheckpointRestored(
        sessionId: String,
        token: TerminalConnectionToken,
        surfaceGeneration: UInt64,
        columns: UInt16,
        rows: UInt16,
    ) {
        guard let managed = sessions[sessionId],
              managed.token === token,
              managed.renderer.nativeSurfaceGeneration == surfaceGeneration,
              token.restored(surfaceGeneration)
        else { return }
        managed.reflow.received(columns: columns, rows: rows)
        renderStateBySession[sessionId] = .rendered
        managed.pendingResize?.cancel()
        if let viewport = managed.renderer.currentViewport {
            deliverResize(viewport, to: managed, sessionId: sessionId, surfaceGeneration: surfaceGeneration)
        }
    }

    public func takeSize(for sessionId: String) {
        guard let managed = sessions[sessionId], let viewport = managed.renderer.currentViewport else { return }
        managed.resizeDelivery.reset()
        resizeViewport(viewport, sessionId: sessionId, surfaceGeneration: managed.renderer.nativeSurfaceGeneration)
    }

    func noteHostSize(_ host: TerminalViewport, sessionId: String, token: TerminalConnectionToken) {
        guard let managed = sessions[sessionId], managed.token === token else { return }
        managed.reflow.received(columns: host.columns, rows: host.rows)
        guard resizeNotesBySession[sessionId] != nil,
              let asked = managed.renderer.currentViewport,
              asked.columns == host.columns, asked.rows == host.rows
        else { return }
        resizeNotesBySession.removeValue(forKey: sessionId)
    }

    private func resizeViewport(_ viewport: TerminalViewport, sessionId: String, surfaceGeneration: UInt64) {
        guard let managed = sessions[sessionId], managed.token.isActive,
              surfaceGeneration != 0, managed.renderer.nativeSurfaceGeneration == surfaceGeneration,
              renderStateBySession[sessionId] == .rendered else { return }
        managed.pendingResize?.cancel()
        managed.pendingResize = Task { [weak self] in
            try? await Task.sleep(for: .milliseconds(25))
            guard let self, !Task.isCancelled, managed.token.isActive, managed.renderer.nativeSurfaceGeneration == surfaceGeneration else { return }
            deliverResize(viewport, to: managed, sessionId: sessionId, surfaceGeneration: surfaceGeneration)
        }
    }

    private func deliverResize(
        _ viewport: TerminalViewport, to managed: ManagedTerminalSession, sessionId: String, surfaceGeneration: UInt64,
    ) {
        guard catalog[sessionId]?.canResize == true else { return }
        let resize = TerminalResizeContext(
            sessionId: sessionId, commandSink: commandSink, lastResize: managed.resizeDelivery,
            token: managed.token,
            runtimeIncarnationId: managed.runtimeIncarnationId, surfaceGeneration: surfaceGeneration,
        )
        if resize.deliver(viewport) {
            #if os(macOS)
                managed.reflow.requested(columns: viewport.columns, rows: viewport.rows)
            #endif
        }
    }

    private func surfaceAttached(sessionId: String, token: TerminalConnectionToken) {
        guard let managed = sessions[sessionId], managed.token === token,
              let attachment = token.attach(managed.renderer.nativeSurfaceGeneration)
        else { return }
        switch attachment {
        case .connect:
            connectToRuntime(sessionId: sessionId, token: token)
        case .refresh:
            managed.pendingResize?.cancel()
            managed.resizeDelivery.reset()
            managed.reflow.cancel()
            resizeNotesBySession.removeValue(forKey: sessionId)
            renderStateBySession[sessionId] = .connecting
            runtimeHandle.refreshTerminal(
                sessionId: sessionId,
                subscriptionId: token.subscriptionId,
                subscriptionGeneration: token.subscriptionGeneration,
            )
        }
    }

    public var viewportOnScreen: TerminalViewport? {
        sessions.values.lazy.compactMap(\.renderer.currentViewport).first
    }

    public func renderState(for sessionId: String) -> TerminalRenderState {
        renderStateBySession[sessionId] ?? .connecting
    }

    public func resizeNote(for sessionId: String) -> String? {
        resizeNotesBySession[sessionId]
    }

    public func retryTerminal(sessionId: String) {
        _ = replaceSession(sessionId: sessionId)
    }

    public func inputError(for sessionId: String) -> String? {
        inputErrorsBySession[sessionId]
    }

    public func clearInputError(for sessionId: String) {
        inputErrorsBySession.removeValue(forKey: sessionId)
    }

    public func file(for sessionId: String) -> TerminalFile? {
        filesBySession[sessionId]
    }

    #if os(macOS)
        public func pasteFiles(_ files: [URL], sessionId: String) {
            guard let incarnation = catalog[sessionId]?.incarnation else { return }
            Task { await paste(files, sessionId: sessionId, incarnation: incarnation) }
        }
    #else
        public func pasteFiles(_ items: [NSItemProvider], sessionId: String) {
            guard let incarnation = catalog[sessionId]?.incarnation else { return }
            let files = items.filter { $0.pictureType != nil || $0.fileType != nil }
            let most = Int(KODOSI_PASTE_MAX_FILES)
            guard files.count <= most else {
                inputErrorsBySession[sessionId] = String(
                    localized: "Kodosi sends up to \(most) files at a time to a session of another computer.",
                    bundle: .module,
                )
                return
            }
            let words = items.filter { $0.pictureType == nil && $0.fileType == nil }
            Task {
                var said: [String] = []
                for item in words {
                    if let text = await FileCopy.words(of: item) {
                        said.append(text)
                    }
                }
                var pictures: [Data] = []
                var copies: [URL] = []
                defer { FileCopy.remove(copies) }
                do {
                    for item in files {
                        if item.pictureType != nil {
                            guard let ready = try await AgentPicture.ready(FileCopy.picture(of: item)) else {
                                throw RuntimeError.operation(String(localized: "Kodosi cannot read this picture.", bundle: .module))
                            }
                            pictures.append(ready)
                        } else {
                            try await copies.append(FileCopy.make(of: item))
                        }
                    }
                } catch {
                    inputErrorsBySession[sessionId] = error.localizedDescription
                    return
                }
                let text = said.joined(separator: " ").trimmingCharacters(in: .whitespacesAndNewlines)
                await paste(copies, sessionId: sessionId, incarnation: incarnation, pictures: pictures, text: text)
            }
        }
    #endif

    private func paste(_ files: [URL], sessionId: String, incarnation: String, pictures: [Data] = [], text: String = "") async {
        guard !files.isEmpty || !pictures.isEmpty || !text.isEmpty, catalog[sessionId]?.incarnation == incarnation else { return }
        do {
            try await commandSink.paste(into: sessionId, incarnation: incarnation, text: text, pictures: pictures, files: files)
        } catch {
            inputErrorsBySession[sessionId] = error.localizedDescription
        }
    }

    public func pastePicture(_ picture: Data, sessionId: String) {
        guard let incarnation = catalog[sessionId]?.incarnation else { return }
        Task {
            guard let ready = await AgentPicture.ready(picture) else {
                inputErrorsBySession[sessionId] = String(localized: "Kodosi cannot read this picture.", bundle: .module)
                return
            }
            await paste([], sessionId: sessionId, incarnation: incarnation, pictures: [ready])
        }
    }

    public func receiveFile(_ event: RuntimeEvent) {
        guard let sessionId = event.string("sessionId"), sessions[sessionId] != nil else { return }
        let name = event.string("name")
        let total = event.uint("total") ?? 0
        switch event.string("state") {
        case "sending":
            let sent = event.uint("sent") ?? 0
            filesBySession[sessionId] = TerminalFile(name: name, sent: sent, total: total, arrived: false)
        case "sent":
            let arrived = TerminalFile(name: name, sent: total, total: total, arrived: true)
            filesBySession[sessionId] = arrived
            Task {
                try? await Task.sleep(for: .seconds(2))
                if filesBySession[sessionId] == arrived {
                    filesBySession.removeValue(forKey: sessionId)
                }
            }
        default:
            filesBySession.removeValue(forKey: sessionId)
            inputErrorsBySession[sessionId] = event.string("message")
        }
    }

    private func recordInputFailure(_ failure: TerminalInputFailure, sessionId: String) {
        inputErrorsBySession[sessionId] = failure.userMessage
        Logger.terminal.error("Terminal input failure for \(sessionId): \(failure.userMessage)")
    }
}
