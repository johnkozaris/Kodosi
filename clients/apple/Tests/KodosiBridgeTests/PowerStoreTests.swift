import Foundation
import KodosiBridge
import Testing

@MainActor
@Test func `sleep and wake checks ignore a confirmation for an older warning`() throws {
    let log = ProjectCommandLog()
    let power = PowerStore(commands: CommandSink { data in
        log.append(data)
        return 0
    })
    func receive(_ warning: String?) throws -> ComputerPower {
        var record: [String: Any] = [
            "deviceId": "desk", "label": "Desk", "here": false, "online": true, "canStart": true, "canSleep": true,
            "system": "mac", "canWake": false, "canTest": true, "keepAwake": "agents",
        ]
        record["sleepWarning"] = warning
        try power.receive(documentEvent("power.state", ["computers": [record]]))
        return try #require(power["desk"])
    }
    let old = try receive(nil)
    let current = try receive("No helper")
    power.sleep(old)
    power.testWake(old)
    #expect(log.take("power.sleep") == nil)
    #expect(log.take("power.test") == nil)
    power.sleep(current)
    power.testWake(current)
    #expect(log.take("power.sleep")?["computer"] as? String == "desk")
    #expect(log.take("power.test")?["deviceId"] as? String == "desk")
}
