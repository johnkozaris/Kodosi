import Foundation
import Observation

public struct SharingApproval: Decodable, Equatable, Identifiable, Sendable {
    public let approvalId: String
    public let title: String
    public let message: String
    public let consent: String
    public let confirm: String
    public let asker: String?
    public let readSeconds: Int

    public var id: String {
        approvalId
    }
}

@MainActor
@Observable
public final class SharingApprovals {
    public private(set) var waiting: [SharingApproval] = []
    @ObservationIgnored private let commands: CommandSink
    @ObservationIgnored private var answering: Set<String> = []

    public init(commands: CommandSink) {
        self.commands = commands
    }

    public var current: SharingApproval? {
        waiting.first
    }

    public func reset() {
        waiting = []
    }

    public func receive(_ event: RuntimeEvent) throws {
        switch event.type {
        case "sharing.approval":
            let approval = try JSONValue.object(event.payload).decode(as: SharingApproval.self)
            guard !answering.contains(approval.id), !waiting.contains(where: { $0.id == approval.id }) else { return }
            waiting.append(approval)
        case "sharing.approvalEnded":
            let id: String = try event.value("approvalId")
            waiting.removeAll { $0.id == id }
        default:
            break
        }
    }

    public func answer(_ approval: SharingApproval, allow: Bool) {
        guard let index = waiting.firstIndex(where: { $0.id == approval.id }) else { return }
        waiting.remove(at: index)
        answering.insert(approval.id)
        commands.perform("sharing.answer", ["approvalId": .string(approval.id), "allow": .bool(allow)]) { [weak self] in
            self?.answering.remove(approval.id)
        }
    }
}
