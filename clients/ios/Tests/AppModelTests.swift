import Foundation
import KodosiBridge
import KodosiDesign
import KodosiKit
@testable import KodosiMobileCore
import KodosiTerminalSessions
import SwiftUI
import Testing

struct AppModelTests {
    private let model = AppModel()
    private let sent = SentCommands()

    init() {
        let sent = sent
        model.sessions.canvas.viewStep = { _, _ in nil }
        model.commands.transport { data in
            RuntimeContract.verify(data)
            sent.append(data)
            return Int32(KODOSI_FFI_OK)
        }
    }

    private func deliver(_ type: String, userId: String? = "user-1", epoch: UInt64 = 1, _ fields: [String: Any] = [:]) throws {
        var payload = fields
        payload["type"] = type
        payload["accountUserId"] = userId ?? NSNull()
        payload["accountEpoch"] = epoch
        let data = try JSONSerialization.data(withJSONObject: payload)
        try model.receive(RuntimeEvent(data))
    }

    @Test func `every event of the runtime reaches somebody`() throws {
        try deliver("account.state", ["step": "ready", "done": 3, "deviceId": "iphone"])
        // Only the app of a computer gets these. The C interface keeps the last for itself.
        #expect(try RuntimeContract.untaken(by: model.receive) == [
            "meeting.notice", "meeting.request", "meeting.state", "project.show", "session.notice", "session.show",
            "system.restart", "term.bell", "term.notification", "sharing.waiting",
        ])
    }

    @Test func `a notification tap survives cold account restoration but not a different sign-in`() throws {
        model.asked = .session("s1")
        try deliver("system.ready", userId: nil, epoch: 0, [:])
        try deliver("account.state", ["step": "ready", "done": 3, "deviceId": "iphone"])
        try deliver("sessions.snapshot", ["sessions": [], "computers": [], "complete": true])
        #expect(model.asked == .session("s1"))
        try deliver("account.state", userId: "user-2", epoch: 2, ["step": "ready", "done": 3, "deviceId": "iphone"])
        #expect(model.asked == nil)
        model.asked = .session("s2")
        try deliver("account.state", userId: nil, epoch: 3, ["step": "signedOut", "done": 0])
        #expect(model.asked == nil)
    }

    @Test func `a talk goes only to a live computer that this account trusts`() throws {
        let trusted: [String: Any] = [
            "devices": [["deviceId": "mac", "label": "Mac", "certIssuedAtMs": 1, "recoveryKey": false, "removal": ""]],
        ]
        model.wantTalk()
        try deliver("system.ready", userId: nil, epoch: 0, [:])
        try deliver("account.state", ["step": "ready", "done": 3, "deviceId": "iphone"])
        try deliver("devices.list", trusted)
        try deliver("power.state", ["computers": [[
            "deviceId": "mac", "label": "Mac", "here": false, "online": true, "canStart": true, "canSleep": false,
            "canWake": false, "canTest": false,
        ]]])
        try deliver("dosi.snapshot", ["dosi": [
            "shared": true, "last": ["device": "mac", "name": "Mac"], "setup": ["picks": []], "agents": [],
            "instructionsEdited": false, "memoryEdited": false, "folder": "", "items": [], "earlier": false, "queued": [], "asks": [],
        ]])
        func show(_ state: String, takesMessages: Bool) throws {
            try deliver("dosi.status", ["dosi": [
                "state": state, "mood": "resting", "line": "", "pending": false, "questions": 0, "news": false,
                "takesMessages": takesMessages, "worksHere": false, "computer": ["device": "mac", "name": "Mac"],
            ]])
        }
        try show("connecting", takesMessages: false)
        #expect(model.asked == .talk && model.dosiTalkComputer == nil)
        try show("idle", takesMessages: true)
        #expect(model.dosiTalkComputer?.device == "mac")
        try deliver("connection.state", ["online": false])
        #expect(model.dosiTalkComputer == nil)
        try deliver("connection.state", ["online": true])

        try model.dosiTalk.begin(with: #require(model.dosiTalkComputer), names: [])
        try deliver("talk.state", ["talk": NSNull()])
        try deliver("power.state", ["computers": [[String: Any]]()])
        #expect(model.dosiTalk.phase == .starting && model.dosiComputer?.device == "mac")
        try deliver("devices.list", ["devices": []])
        #expect(model.dosiTalk.phase == .off && model.dosiTalk.computer == nil)
        #expect(sent.types.contains("talk.stop"))
        try deliver("account.state", userId: "user-2", epoch: 2, ["step": "ready", "done": 3, "deviceId": "iphone"])
        #expect(model.asked == nil && model.dosi.snapshot == nil)
    }

    @Test func `sign in opens only secure pages and gives the answer back`() throws {
        try deliver("account.state", userId: nil, ["step": "signedOut", "done": 0])
        model.account.signIn()
        #expect(sent.types.last == "auth.login.start")
        try deliver("account.state", userId: nil, ["step": "browser", "done": 1, "page": "http://example.com"])
        #expect(model.account.state.step == .browser)
        #expect(model.account.signInPage == nil)
        let page = "https://auth.kodosi.com/realms/kodosi/protocol/openid-connect/auth?state=s"
        try deliver("account.state", userId: nil, ["step": "browser", "done": 1, "page": page])
        #expect(model.account.signInPage?.absoluteString == page)
        try model.account.finishSignIn(with: #require(URL(string: "com.kodosi:/auth?state=s&code=c")))
        #expect(sent.types.last == "auth.login.finish")

        try deliver("account.state", epoch: 2, ["step": "ready", "done": 3, "deviceId": "iphone"])
        model.account.deleteAccount()
        try deliver("account.state", epoch: 2, [
            "step": "ready", "done": 3, "deviceId": "iphone", "deletion": ["page": "http://auth.kodosi.com/delete"],
        ])
        #expect(model.account.state.deletion != nil)
        #expect(model.account.deletionPage == nil)
    }

    @Test func `newer account epoch clears earlier state`() throws {
        try deliver("account.state", ["step": "ready", "done": 3, "deviceId": "iphone"])
        try deliver("sessions.snapshot", ["sessions": [session(id: "s1")], "computers": [], "complete": true])
        try deliver("sharing.approval", [
            "approvalId": UUID().uuidString.lowercased(), "operation": "project.invite", "title": "Invite Ana to Release?",
            "message": "Ana sees its chat and tasks and gets full control of your terminal in it.",
            "consent": "I trust Ana with my computer.", "confirm": "Invite", "asker": NSNull(), "readSeconds": 5,
        ])
        #expect(model.sessions.entries.count == 1)
        #expect(model.approvals.current?.confirm == "Invite")
        try deliver("sessions.snapshot", userId: "user-2", epoch: 2, ["sessions": [], "computers": [], "complete": true])
        #expect(model.sessions.entries.count == 1)
        try deliver("account.state", userId: "user-2", epoch: 2, ["step": "ready", "done": 3, "deviceId": "iphone"])
        #expect(model.sessions.entries.isEmpty)
        #expect(model.approvals.current == nil)
        #expect(model.account.userId == "user-2")
    }

    private func session(id: String) -> [String: Any] {
        [
            "id": id, "incarnationId": "\(id)-1", "kind": "remote", "program": "claude",
            "programStatus": ["state": "working"], "working": true, "name": id, "isOwner": true, "status": "running",
            "attention": false, "needsYou": false, "hidden": false, "connectionState": "connected", "sharedWith": [], "shownFace": "terminal",
            // What the engine says of a running session that this phone reaches.
            "isConnected": true, "canOpen": true, "canControl": true, "canClose": true, "canLeave": false, "canAsk": true, "canMention": true, "offersContinue": false,
            "canSwitchFace": false, "showsChat": false, "showsChatProgress": false, "waitsForConnection": false,
            "hostOffline": false, "unreachable": false, "isTroubled": false, "hasPrivateDesktop": true,
            "hostLabel": "Studio", "statusLabel": "Running",
        ]
    }
}

extension CommandSink {
    func transport(_ answer: @escaping @MainActor (Data) -> Int32?) {
        transport = { data in MainActor.assumeIsolated { answer(data) } }
    }
}

final class SentCommands: @unchecked Sendable {
    private let lock = NSLock()
    private var values: [[String: Any]] = []

    func append(_ data: Data) {
        guard let value = try? JSONSerialization.jsonObject(with: data) as? [String: Any] else { return }
        lock.withLock { values.append(value) }
    }

    var types: [String] {
        lock.withLock { values.compactMap { $0["type"] as? String } }
    }
}
