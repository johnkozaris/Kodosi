import Foundation

public struct MyDeviceEntry: Decodable, Equatable, Identifiable, Sendable {
    public let deviceId: String
    public let label: String
    public let certIssuedAtMs: UInt64
    public let recoveryKey: Bool
    /// What the person gives up when they remove it.
    public let removal: String
    public var id: String {
        deviceId
    }

    public var title: String {
        recoveryKey ? String(localized: "Recovery key", bundle: .module) : label
    }
}

public struct DeviceLinkRequest: Decodable, Equatable, Identifiable, Sendable {
    public let requestId: String
    public let deviceLabel: String
    public var id: String {
        requestId
    }
}

/// A device wants to start fresh. The other devices can stop it until then.
public struct DeviceReset: Decodable, Equatable, Sendable {
    public let resetId: String
    public let deviceLabel: String
    private let readyAtMs: Int64
    /// It may start now.
    public let ready: Bool

    public var readyAt: Date {
        Date(timeIntervalSince1970: TimeInterval(readyAtMs) / 1000)
    }
}
