import Foundation
import KodosiBridge
import KodosiKit
@testable import KodosiMobileCore
import Testing

struct SessionControllerTests {
    private let model = AppModel()

    init() throws {
        model.sessions.canvas.viewStep = { _, _ in nil }
        model.commands.transport { data in
            RuntimeContract.verify(data)
            return Int32(KODOSI_FFI_OK)
        }
        try deliver("account.state", ["step": "ready", "done": 3, "deviceId": "iphone"])
        try deliver("sessions.snapshot", ["sessions": [sessionEntry("s1")], "computers": [], "complete": true])
    }

    @Test(arguments: [false, true])
    func `a session moves only to a restart of itself on the same computer of the same person`(ending: Bool) throws {
        let controller = SessionController(sessionId: "s1", visits: model.visits, lock: model.lock, account: model.account)
        controller.appear(active: true)
        try deliver("sessions.snapshot", ["sessions": [
            sessionEntry("elsewhere", host: "Air", restoredFrom: "s1"),
            sessionEntry("someone", owner: false, restoredFrom: "s1"),
            sessionEntry("other", restoredFrom: "s9"),
        ], "computers": [], "complete": true])
        controller.refresh()
        #expect(controller.sessionId == "s1")
        if ending { controller.noteEnding() }
        try deliver("sessions.snapshot", ["sessions": [sessionEntry("s2", restoredFrom: "s1")], "computers": [], "complete": true])
        controller.refresh()
        #expect(controller.sessionId == (ending ? "s1" : "s2"))
        controller.disappear()
    }

    private func deliver(_ type: String, _ fields: [String: Any] = [:]) throws {
        var payload = fields
        payload["type"] = type
        payload["accountUserId"] = "user-1"
        payload["accountEpoch"] = 1
        let data = try JSONSerialization.data(withJSONObject: payload)
        try model.receive(RuntimeEvent(data))
    }
}

private func sessionEntry(
    _ id: String,
    owner: Bool = true,
    host: String = "Studio",
    restoredFrom: String? = nil,
) -> [String: Any] {
    var entry: [String: Any] = [
        "id": id, "incarnationId": "\(id)-1", "kind": "remote", "program": "claude",
        "programStatus": ["state": "working"], "working": true, "name": id, "isOwner": owner, "status": "running",
        "attention": false, "needsYou": false, "hidden": false, "connectionState": "connecting", "sharedWith": [], "shownFace": "terminal", "hostName": host, "hostDeviceId": "device-\(host)",
        "ownerUserId": owner ? "user-1" : "user-2", "ownerName": owner ? "Me" : "Maria",
        // What the engine says while this phone connects. A connected session gets a terminal, and the engine gives it its look.
        "isConnected": false, "canOpen": true, "canControl": false, "canClose": false, "canLeave": false, "canAsk": false, "canMention": true, "offersContinue": false,
        "canSwitchFace": false, "showsChat": false, "showsChatProgress": false, "waitsForConnection": false,
        "hostOffline": false, "unreachable": false, "isTroubled": false, "hasPrivateDesktop": false,
        "hostLabel": host, "statusLabel": "Connecting",
    ]
    if let restoredFrom {
        entry["restoredFrom"] = restoredFrom
    }
    return entry
}
