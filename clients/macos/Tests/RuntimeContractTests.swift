import Foundation
import KodosiBridge
@testable import KodosiDesktopCore

extension CommandSink {
    func transport(_ answer: @escaping @MainActor (Data) -> Int32?) {
        transport = { data in MainActor.assumeIsolated { answer(data) } }
    }
}

func runtimeEvent(_ type: String, epoch: UInt64 = 1, userId: String? = "owner", fields: [String: JSONValue] = [:]) throws -> RuntimeEvent {
    var value = fields
    value["type"] = .string(type)
    value["accountEpoch"] = .uint(epoch)
    value["accountUserId"] = userId.map(JSONValue.string) ?? .null
    return try RuntimeEvent(JSONEncoder().encode(value))
}

func runtimeReady(epoch: UInt64 = 1, userId: String? = "owner") throws -> RuntimeEvent {
    try runtimeEvent("system.ready", epoch: epoch, userId: userId, fields: [
        "protocolVersion": .int(Int64(RuntimeHandle.expectedProtocolVersion)), "awaySeconds": .uint(180),
    ])
}

func runtimeSession(_ id: String = "01992e43-53db-7040-8e02-f6ebf4149b28", kind: String = "remote",
                    connection: String = "offline", ownerUserId: String? = nil,
                    hostDeviceId: String? = nil) throws -> RuntimeSession
{
    try JSONDecoder().decode(RuntimeSession.self, from: JSONEncoder().encode(
        sessionFields(id, kind: kind, connection: connection, ownerUserId: ownerUserId, hostDeviceId: hostDeviceId),
    ))
}

func sessionFields(_ id: String, kind: String = "remote", connection: String = "offline", ownerUserId: String? = nil,
                   hostDeviceId: String? = nil) -> [String: JSONValue]
{
    // What the engine says a person can do with a session in this state.
    let reached = connection == "connected" || connection == "local"
    var fields: [String: JSONValue] = [
        "id": .string(id), "incarnationId": .string("01992e43-53db-7040-8e02-f6ebf4149b29"),
        "kind": .string(kind), "name": .string("Terminal"), "workingDir": .string("/remote/project"),
        "isOwner": .bool(true), "status": .string("running"), "attention": .bool(false), "needsYou": .bool(false),
        "hidden": .bool(false), "working": .bool(false),
        "connectionState": .string(connection),
        "sharedWith": .array([]), "shownFace": .string("terminal"),
        "isConnected": .bool(reached), "canOpen": .bool(true), "canControl": .bool(reached), "canClose": .bool(reached),
        "canLeave": .bool(false), "canAsk": .bool(false), "canMention": .bool(false),
        "offersContinue": .bool(false), "canSwitchFace": .bool(false), "showsChat": .bool(false),
        "showsChatProgress": .bool(false), "waitsForConnection": .bool(false), "hostOffline": .bool(false),
        "unreachable": .bool(false), "isTroubled": .bool(false), "hasPrivateDesktop": .bool(reached),
        "hostLabel": .string("Studio"), "statusLabel": .string(reached ? "Running" : "Not connected"),
        "folderName": .string("project"),
    ]
    fields["ownerUserId"] = ownerUserId.map(JSONValue.string)
    fields["hostDeviceId"] = hostDeviceId.map(JSONValue.string)
    return fields
}

func sessionsSnapshot(_ ids: String..., connection: String = "offline") throws -> RuntimeEvent {
    try runtimeEvent("sessions.snapshot", fields: [
        "sessions": .array(ids.map { .object(sessionFields($0, connection: connection)) }), "computers": [], "complete": true,
    ])
}
