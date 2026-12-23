import Foundation
import KodosiBridge

/// Names that tell the person's devices apart, also when several have the same one.
@MainActor
public struct DeviceLabels {
    private let devices: [String: String]
    private let requests: [String: String]
    private let ambiguousRequests: Set<String>

    public init(account: AccountStore, hosts: [RuntimeSession]) {
        let here = ThisDevice.title
        var names: [String: String] = [:]
        for host in hosts where host.kind == .remote {
            if let id = host.hostDeviceId, names[id] == nil || host.hostName != nil {
                names[id] = host.hostLabel
            }
        }
        for device in account.devices {
            names[device.id] = device.title
        }
        devices = Self.labels(names, reserving: [Self.key(here)]) { id, name, reference in
            id == account.selfDeviceId ? here : "\(name) · \(reference)"
        }

        let pending = Dictionary(account.deviceRequests.map { ($0.id, $0.deviceLabel) }, uniquingKeysWith: { first, _ in first })
        let enrolledNames = Set(names.values.map(Self.key))
        let requestLabels = Self.labels(pending, reserving: enrolledNames) { _, name, reference in
            String(localized: "\(name) · request \(reference)")
        }
        requests = requestLabels
        ambiguousRequests = enrolledNames.union(pending.compactMap { id, name in requestLabels[id] != name ? Self.key(name) : nil })
    }

    public func device(_ target: MyDeviceEntry) -> String {
        devices[target.id] ?? target.title
    }

    public func host(_ target: RuntimeSession) -> String {
        target.kind == .remote ? target.hostDeviceId.flatMap { devices[$0] } ?? target.hostLabel : target.hostLabel
    }

    public func request(_ target: DeviceLinkRequest) -> String {
        requests[target.id] ?? target.deviceLabel
    }

    public func needsCodeContext(_ name: String) -> Bool {
        ambiguousRequests.contains(Self.key(name))
    }

    private static func key(_ name: String) -> String {
        name.trimmingCharacters(in: .whitespacesAndNewlines).lowercased()
    }

    private static func labels(_ names: [String: String], reserving: Set<String>,
                               qualify: (String, String, Substring) -> String) -> [String: String]
    {
        var labels = names
        for (name, group) in Dictionary(grouping: names, by: { key($0.value) }) where group.count > 1 || reserving.contains(name) {
            var length = 8
            while Set(group.map { $0.key.suffix(length) }).count < group.count {
                length += 1
            }
            for (id, label) in group {
                labels[id] = qualify(id, label, id.suffix(length))
            }
        }
        return labels
    }
}

public extension AppCore {
    var deviceLabels: DeviceLabels {
        DeviceLabels(account: account, hosts: sessions.entries + dosi.canvases)
    }
}
