import Foundation
import KodosiBridge

public struct NotesAskRequest: Decodable, Sendable {
    public let requestId: String
    public let targetId: String
    public let text: String
    public let sketch: Bool?
    public let ink: String?

    public var inkData: Data? {
        guard let ink, ink.utf8.count <= 4 * 1024 * 1024, ink.hasPrefix("iVBORw0KGgo") else { return nil }
        return Data(base64Encoded: ink)
    }
}

public struct NotesAskArtwork: Encodable, Equatable, Sendable {
    public let name: String
    public let mime: String
    public let data: String

    public init(name: String, mime: String, data: String) {
        self.name = name
        self.mime = mime
        self.data = data
    }
}

public struct NotesAskUpdate: Encodable, Equatable, Sendable {
    public enum Status: String, Encodable, Sendable {
        case working, done, error
    }

    public let requestId: String
    public let status: Status
    public let text: String?
    public let artwork: NotesAskArtwork?
    public let error: String?

    public init(requestId: String, status: Status, text: String? = nil, artwork: NotesAskArtwork? = nil, error: String? = nil) {
        self.requestId = requestId
        self.status = status
        self.text = text
        self.artwork = artwork
        self.error = error
    }
}

/// Runs inline Ask requests from Notes without switching views or mixing up concurrent turns.
@MainActor
public final class NotesAskController {
    private static let maxArtworkBytes = 4 * 1024 * 1024
    private static let maxSvgBytes = 160 * 1024
    private var tasks: [String: Task<Void, Never>] = [:]

    public init() {}

    public func cancel(_ requestId: String) {
        tasks.removeValue(forKey: requestId)?.cancel()
    }

    public func cancelAll() {
        for task in tasks.values {
            task.cancel()
        }
        tasks.removeAll()
    }

    public func startDosi(
        request: NotesAskRequest,
        dosi: DosiStore,
        canvas: CanvasStore,
        canvasSession: @escaping @MainActor () -> RuntimeSession?,
        computer: DosiComputer?,
        context: DosiContext,
        deliver: @escaping @MainActor (NotesAskUpdate) -> Void,
    ) async -> Bool {
        let trimmed = request.text.trimmingCharacters(in: .whitespacesAndNewlines)
        guard !trimmed.isEmpty || request.inkData != nil else { return false }
        let baselineTurns = Set(dosi.items.map(\.turn))
        let baselineCanvas = Self.canvasRevisions(canvasSession()?.canvas)
        let pictures: [Data]
        if let raw = request.inkData {
            guard let prepared = await ChatDraftPicture.ready(raw) else { return false }
            pictures = [prepared.data]
        } else {
            pictures = []
        }
        do {
            try await dosi.send(trimmed, context: context, to: computer, pictures: pictures)
        } catch {
            deliver(NotesAskUpdate(requestId: request.requestId, status: .error, error: error.localizedDescription))
            return false
        }

        tasks[request.requestId]?.cancel()
        tasks[request.requestId] = Task { @MainActor [weak self] in
            defer { self?.tasks.removeValue(forKey: request.requestId) }
            var myTurn: String?
            var seenBusy = false
            let deadline = ContinuousClock.now + .seconds(300)
            while !Task.isCancelled, ContinuousClock.now < deadline {
                let items = dosi.items
                if myTurn == nil {
                    myTurn = Self.locateDosiTurn(in: items, baselineTurns: baselineTurns, sentText: trimmed)
                }
                if let turn = myTurn {
                    let turnItems = items.filter { $0.turn == turn }
                    let hasLive = turnItems.contains { $0.body.live }
                    let laterTurnExists = items.last.map { $0.turn != turn && !baselineTurns.contains($0.turn) } ?? false
                    if dosi.busy { seenBusy = true }
                    let texts = turnItems.compactMap { item -> String? in
                        if case let .text(words, _) = item.body { return words.trimmingCharacters(in: .whitespacesAndNewlines) }
                        return nil
                    }.filter { !$0.isEmpty }
                    let failure = turnItems.compactMap { item -> String? in
                        if case let .notice(notice) = item.body, notice.tone == .failed || notice.tone == .stopped {
                            return notice.text ?? notice.tone.rawValue
                        }
                        return nil
                    }.last
                    let finished = !hasLive && (laterTurnExists || (!dosi.busy && (seenBusy || !texts.isEmpty || failure != nil)))
                    if finished {
                        let replyText = texts.joined(separator: "\n\n")
                        let artwork = await Self.loadNewArtwork(
                            from: canvasSession(),
                            preferredKeys: [],
                            baseline: baselineCanvas,
                            store: canvas,
                        )
                        guard !Task.isCancelled else { return }
                        if replyText.isEmpty, artwork == nil, let failure {
                            deliver(NotesAskUpdate(requestId: request.requestId, status: .error, error: failure))
                        } else if replyText.isEmpty, artwork == nil {
                            deliver(NotesAskUpdate(requestId: request.requestId, status: .error))
                        } else {
                            deliver(NotesAskUpdate(
                                requestId: request.requestId,
                                status: .done,
                                text: replyText.isEmpty ? nil : replyText,
                                artwork: artwork,
                            ))
                        }
                        return
                    }
                }
                try? await Task.sleep(for: .milliseconds(250))
            }
            if !Task.isCancelled {
                deliver(NotesAskUpdate(requestId: request.requestId, status: .error))
            }
        }
        return true
    }

    public func startSession(
        request: NotesAskRequest,
        session: RuntimeSession,
        sessionLookup: @escaping @MainActor () -> RuntimeSession?,
        chat: SessionChat,
        canvas: CanvasStore,
        deliver: @escaping @MainActor (NotesAskUpdate) -> Void,
    ) async -> Bool {
        let trimmed = request.text.trimmingCharacters(in: .whitespacesAndNewlines)
        guard !trimmed.isEmpty || request.inkData != nil else { return false }
        let baselineIds = Set(chat.items.map(\.id))
        let baselineCanvas = Self.canvasRevisions(session.canvas)
        let pictures: [Data]
        if let raw = request.inkData {
            guard let prepared = await ChatDraftPicture.ready(raw) else { return false }
            pictures = [prepared.data]
        } else {
            pictures = []
        }
        let messageId = UUIDv7.generate()
        let ok = await chat.sendStandalone(
            trimmed,
            pictures: pictures,
            messageId: messageId,
            promptFor: (session.agent.rawValue, session.incarnationId),
        )
        guard ok else { return false }

        tasks[request.requestId]?.cancel()
        tasks[request.requestId] = Task { @MainActor [weak self] in
            defer { self?.tasks.removeValue(forKey: request.requestId) }
            let watcher = Task { await chat.watch() }
            defer { watcher.cancel() }

            var myPersonId: String?
            let deadline = ContinuousClock.now + .seconds(300)
            while !Task.isCancelled, ContinuousClock.now < deadline {
                if let failure = chat.failure, myPersonId == nil {
                    deliver(NotesAskUpdate(requestId: request.requestId, status: .error, error: failure))
                    return
                }
                let items = chat.items
                if myPersonId == nil {
                    myPersonId = Self.locateSessionPrompt(
                        in: items,
                        messageId: messageId,
                        baselineIds: baselineIds,
                        sentText: trimmed,
                    )
                }
                if let personId = myPersonId,
                   let startIdx = items.firstIndex(where: { $0.id == personId })
                {
                    let slice = Self.turnSlice(after: startIdx, in: items)
                    let texts = slice.items.compactMap { item -> String? in
                        if case let .text(words, _) = item.body { return words.trimmingCharacters(in: .whitespacesAndNewlines) }
                        return nil
                    }.filter { !$0.isEmpty }
                    let hasLive = slice.items.contains { item in
                        if case let .text(_, live) = item.body { return live }
                        return false
                    }
                    let canvasKeys = slice.items.compactMap { item -> String? in
                        if case let .canvasFile(key, _) = item.body { return key }
                        return nil
                    }
                    let failedNote = slice.items.compactMap { item -> String? in
                        if case let .note(.failed(error, _)) = item.body { return error }
                        return nil
                    }.last
                    let finished = !hasLive && (
                        slice.ended != nil ||
                            slice.followedByNextPerson ||
                            (!chat.working && (!texts.isEmpty || !canvasKeys.isEmpty || failedNote != nil))
                    )
                    if finished {
                        if let end = slice.ended, end != .done, texts.isEmpty, canvasKeys.isEmpty {
                            deliver(NotesAskUpdate(
                                requestId: request.requestId,
                                status: .error,
                                error: failedNote,
                            ))
                            return
                        }
                        let replyText = texts.joined(separator: "\n\n")
                        let artwork = await Self.loadNewArtwork(
                            from: sessionLookup() ?? session,
                            preferredKeys: canvasKeys,
                            baseline: baselineCanvas,
                            store: canvas,
                        )
                        guard !Task.isCancelled else { return }
                        if replyText.isEmpty, artwork == nil {
                            deliver(NotesAskUpdate(
                                requestId: request.requestId,
                                status: .error,
                                error: failedNote,
                            ))
                        } else {
                            deliver(NotesAskUpdate(
                                requestId: request.requestId,
                                status: .done,
                                text: replyText.isEmpty ? nil : replyText,
                                artwork: artwork,
                            ))
                        }
                        return
                    }
                }
                try? await Task.sleep(for: .milliseconds(250))
            }
            if !Task.isCancelled {
                deliver(NotesAskUpdate(requestId: request.requestId, status: .error))
            }
        }
        return true
    }

    private static func canvasRevisions(_ canvas: Canvas?) -> [String: UInt64] {
        guard let items = canvas?.items else { return [:] }
        return Dictionary(uniqueKeysWithValues: items.map { ($0.key, $0.revision) })
    }

    private static func locateDosiTurn(in items: [DosiItem], baselineTurns: Set<String>, sentText: String) -> String? {
        for item in items {
            guard !baselineTurns.contains(item.turn) else { continue }
            if case let .person(words, _) = item.body, words.trimmingCharacters(in: .whitespacesAndNewlines) == sentText {
                return item.turn
            }
        }
        for item in items {
            guard !baselineTurns.contains(item.turn) else { continue }
            if case .person = item.body { return item.turn }
        }
        return nil
    }

    private static func locateSessionPrompt(
        in items: [ChatItem],
        messageId: String,
        baselineIds: Set<String>,
        sentText: String,
    ) -> String? {
        if items.contains(where: { $0.id == messageId }) {
            return messageId
        }
        for item in items where !baselineIds.contains(item.id) {
            if case let .person(said, _) = item.body,
               said.text.trimmingCharacters(in: .whitespacesAndNewlines) == sentText
            {
                return item.id
            }
        }
        for item in items where !baselineIds.contains(item.id) {
            if case .person = item.body { return item.id }
        }
        return nil
    }

    private struct Slice {
        let items: [ChatItem]
        let ended: TurnEnd?
        let followedByNextPerson: Bool
    }

    private static func turnSlice(after index: Int, in items: [ChatItem]) -> Slice {
        var collected: [ChatItem] = []
        guard index + 1 < items.count else {
            return Slice(items: [], ended: nil, followedByNextPerson: false)
        }
        for item in items[(index + 1)...] {
            switch item.body {
            case .person:
                return Slice(items: collected, ended: nil, followedByNextPerson: true)
            case let .turn(end, _):
                return Slice(items: collected, ended: end, followedByNextPerson: false)
            default:
                collected.append(item)
            }
        }
        return Slice(items: collected, ended: nil, followedByNextPerson: false)
    }

    private static func loadNewArtwork(
        from session: RuntimeSession?,
        preferredKeys: [String],
        baseline: [String: UInt64],
        store: CanvasStore,
    ) async -> NotesAskArtwork? {
        guard let session, let items = session.canvas?.items else { return nil }
        let preferred = Set(preferredKeys)
        let changed = items.filter { item in
            guard item.kind == .picture, !item.missing else { return false }
            let limit = item.name.lowercased().hasSuffix(".svg") ? maxSvgBytes : maxArtworkBytes
            guard item.bytes > 0, Int(item.bytes) <= limit else { return false }
            return preferred.contains(item.key) || baseline[item.key] != item.revision
        }
        // Prefer .ink.svg sketches over general pictures, then newest changed item.
        let picked = changed.sorted { lhs, rhs in
            let lSketch = lhs.name.lowercased().hasSuffix(".ink.svg")
            let rSketch = rhs.name.lowercased().hasSuffix(".ink.svg")
            if lSketch != rSketch { return lSketch }
            return lhs.changed > rhs.changed
        }.first
        guard let picked else { return nil }
        guard let (_, data) = try? await store.content(of: picked, in: session.id), !data.isEmpty else { return nil }
        let ext = (picked.name as NSString).pathExtension.lowercased()
        let mime = switch ext {
        case "svg": "image/svg+xml"
        case "jpg", "jpeg": "image/jpeg"
        case "webp": "image/webp"
        case "gif": "image/gif"
        default: "image/png"
        }
        return NotesAskArtwork(name: picked.name, mime: mime, data: data.base64EncodedString())
    }
}
