import Foundation
import KodosiBridge
@testable import KodosiMobileCore
import Testing

struct ShareInboxTests {
    private let inbox = ShareInbox(root: URL.cachesDirectory.appending(path: UUID().uuidString))

    private func give(_ model: AppModel, _ type: String, _ user: String?, _ epoch: Int, _ fields: [String: Any]) throws {
        var payload = fields
        payload["type"] = type
        payload["accountUserId"] = user ?? NSNull()
        payload["accountEpoch"] = epoch
        try model.receive(JSONDecoder().decode(RuntimeEvent.self, from: JSONSerialization.data(withJSONObject: payload)))
    }

    @Test(.timeLimit(.minutes(1))) func `a locked app restoring the same account keeps pending shares until unlock`() async throws {
        defer { try? FileManager.default.removeItem(at: inbox.root) }
        let owner = try #require(try inbox.bind(to: "first"))
        var saved = try inbox.begin(for: owner)
        saved.text = "Private caption"
        try inbox.publish(saved, for: owner)
        let suite = UUID().uuidString
        let defaults = try #require(UserDefaults(suiteName: suite))
        defer { defaults.removePersistentDomain(forName: suite) }
        defaults.set(true, forKey: AppLock.storageKey)
        let lock = AppLock(defaults: defaults, canProve: { true }, ask: { .proved })
        let model = AppModel(shareInbox: inbox, lock: lock)
        model.sessions.canvas.viewStep = { _, _ in nil }
        let ready: [String: Any] = ["step": "ready", "done": 3, "deviceId": "phone"]
        try give(model, "account.state", "first", 1, ready)
        try give(model, "system.ready", nil, 2, ["protocolVersion": RuntimeHandle.expectedProtocolVersion])
        try give(model, "account.state", nil, 2, ["step": "restoring", "done": 0, "message": "Kodosi could not read your saved sign-in."])
        model.resolveShares()
        #expect(try inbox.items(for: owner) == [saved])
        try give(model, "account.state", "first", 3, ready)
        #expect(lock.locked && model.shares.items.isEmpty && !model.shares.reviewing)
        lock.unlock()
        await lock.authentication?.value
        model.resolveShares()
        #expect(!lock.locked && model.shares.items == [saved] && model.asked == nil)
    }

    @Test func `one share sends once and only its receipt consumes the private copy`() async throws {
        defer { try? FileManager.default.removeItem(at: inbox.root) }
        let model = AppModel(shareInbox: inbox)
        model.sessions.canvas.viewStep = { _, _ in nil }
        try give(model, "account.state", "first", 1, ["step": "ready", "done": 3, "deviceId": "phone"])
        try give(model, "devices.list", "first", 1, [
            "devices": [["deviceId": "mac", "label": "Mac", "certIssuedAtMs": 1, "recoveryKey": false, "removal": ""]],
        ])
        try give(model, "dosi.status", "first", 1, ["dosi": [
            "state": "idle", "mood": "resting", "line": "", "pending": false, "questions": 0, "news": false, "takesMessages": true,
            "worksHere": false,
        ]])
        try give(model, "dosi.snapshot", "first", 1, ["dosi": [
            "shared": true, "last": ["device": "mac", "name": "Mac"],
            "setup": ["picks": []], "agents": [], "instructionsEdited": false, "memoryEdited": false,
            "folder": "", "items": [], "earlier": false, "queued": [], "asks": [],
        ]])
        model.dosi.draft = "Unsent draft"
        model.resolveShares()
        let owner = try #require(model.shares.owner)
        let start = Date(timeIntervalSince1970: Date.now.timeIntervalSince1970.rounded(.down))
        var previous = try inbox.begin(for: owner, now: start)
        previous.text = "Keep this share"
        try inbox.publish(previous, for: owner)
        var item = try inbox.begin(for: owner, now: start.addingTimeInterval(0.1))
        item.text = "Shared caption"
        try inbox.publish(item, for: owner)
        model.resolveShares(review: true)
        #expect(previous.created < item.created && model.shares.items == [previous, item])

        var requests: [String] = []
        model.commands.transport { data in
            RuntimeContract.verify(data)
            let command = try? JSONDecoder().decode([String: JSONValue].self, from: data)
            if command?["type"] == .string("dosi.send"), let id = command?["requestId"]?.stringValue {
                #expect(command?["text"] == .string("Shared caption"))
                requests.append(id)
            }
            return 0
        }
        let target = try ShareTarget.dosi(#require(model.dosiComputer))
        model.chooseShareTarget(target)
        #expect(requests.isEmpty)
        let action = model.shareAction(for: target, files: false)
        func send() async throws {
            try await model.sendShare(item, attachments: DraftAttachments(), to: target, action: action)
        }

        let first = Task.immediate { try await send() }
        try #require(model.shares.sending == item.id)
        await #expect(throws: RuntimeError.unavailable) { try await send() }
        try #require(requests.count == 1)
        try give(model, "command.error", "first", 1, ["requestId": requests[0], "operation": "dosi.send", "cause": "notSent", "message": "Offline"])
        await #expect(throws: RuntimeError.notSent("Offline")) { try await first.value }
        #expect(try inbox.items(for: owner) == [previous, item])

        let retry = Task.immediate { try await send() }
        try #require(requests.count == 2)
        #expect(try inbox.items(for: owner).last?.attempted == target.title)
        try give(model, "command.done", "first", 1, ["requestId": requests[1], "operation": "dosi.send"])
        try await retry.value
        #expect(try inbox.items(for: owner) == [previous])
        #expect(model.dosi.draft == "Unsent draft" && !model.shares.reviewing)
    }

    @Test func `an open extension cannot publish into another sign-in`() throws {
        defer { try? FileManager.default.removeItem(at: inbox.root) }
        let first = try #require(try inbox.bind(to: "first"))
        var saved = try inbox.begin(for: first)
        saved.text = "Private caption"
        try inbox.publish(saved, for: first)
        var unfinished = try inbox.begin(for: first)
        unfinished.text = "Still open in the share sheet"

        let reopened = ShareInbox(root: inbox.root)
        #expect(try reopened.bind(to: "first") == first)
        #expect(try reopened.items(for: first) == [saved])
        _ = try reopened.bind(to: nil)
        #expect(try reopened.owner() == nil)
        let second = try #require(try reopened.bind(to: "second"))
        #expect(throws: ShareInbox.Failure.signedOut) { try inbox.publish(unfinished, for: first) }
        #expect(try reopened.items(for: second).isEmpty)
        let returned = try #require(try reopened.bind(to: "first"))
        #expect(returned.generation != first.generation)
        #expect(try reopened.items(for: returned).isEmpty)
    }

    @Test func `a full inbox refuses a share without evicting an unhandled one and expires abandoned imports`() throws {
        defer { try? FileManager.default.removeItem(at: inbox.root) }
        let owner = try #require(try inbox.bind(to: "first"))
        let now = Date()
        var saved = try inbox.begin(for: owner, now: now)
        saved.text = "Keep this"
        try inbox.publish(saved, for: owner)
        for _ in 0 ..< 3 {
            _ = try inbox.begin(for: owner, now: now)
        }
        #expect(throws: ShareInbox.Failure.full) { try inbox.begin(for: owner, now: now) }
        #expect(try inbox.items(for: owner, now: now.addingTimeInterval(3601)) == [saved])
        _ = try inbox.begin(for: owner, now: now.addingTimeInterval(3601))
        #expect(try inbox.items(for: owner, now: now.addingTimeInterval(8 * 86400)).isEmpty)
    }

    @Test func `file imports cannot escape the protected share or exceed its remaining byte budget`() throws {
        defer { try? FileManager.default.removeItem(at: inbox.root) }
        let owner = try #require(try inbox.bind(to: "first"))
        var item = try inbox.begin(for: owner)
        let source = inbox.root.appending(path: "source")
        try Data([1, 2, 3]).write(to: source)
        #expect(throws: ShareInbox.Failure.unreadable) { try inbox.copy(source, name: "../owner", index: 0, into: item, remaining: 3) }
        #expect(throws: ShareInbox.Failure.unreadable) { try inbox.copy(source, name: "private", index: 0, into: item, remaining: 3, external: true) }
        #expect(throws: ShareInbox.Failure.tooLarge) { try inbox.copy(source, name: "same.pdf", index: 0, into: item, remaining: 2) }
        for index in 0 ..< 2 {
            #expect(try inbox.copy(source, name: "same.pdf", index: index, into: item, remaining: 3) == 3)
            item.names.append("same.pdf")
        }
        let files = inbox.files(of: item)
        #expect(Set(files).count == 2)
        #expect(try Data(contentsOf: files[1]) == Data([1, 2, 3]))
        let attributes = try FileManager.default.attributesOfItem(atPath: files[0].path)
        #expect(attributes[.posixPermissions] as? Int == 0o600)
        #if !targetEnvironment(simulator)
            #expect(attributes[.protectionKey] as? String == FileProtectionType.complete.rawValue)
        #endif
        try inbox.remove(item)
        #expect(!FileManager.default.fileExists(atPath: files[0].path))
        #expect(FileManager.default.fileExists(atPath: source.path))
    }
}
