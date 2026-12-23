import Foundation
import KodosiBridge

public extension RuntimeSession {
    /// What a notification of it says.
    var alert: String? {
        programStatus?.caption ?? sign?.label
    }

    func mark(rested: AgentMark.Activity) -> AgentMark.Activity {
        if let progress {
            return .progress(progress)
        }
        return working ? .working : rested
    }

    var agent: AgentKind {
        AgentKind(program: program)
    }

    func leadingSummary(_ summaryFirst: Bool) -> String? {
        guard summaryFirst, agent.isAgent, !isTroubled, connectionState != .connecting, status == .running else { return nil }
        return activity
    }

    var projectSharingLabel: String? {
        guard projectId != nil else { return nil }
        return projectName.map { String(localized: "Shared with project \($0)", bundle: .module) }
            ?? String(localized: "Shared with a project", bundle: .module)
    }

    func ownerAccessLabel(_ personName: (String) -> String) -> String {
        if let projectSharingLabel { return projectSharingLabel }
        return sharedWith.isEmpty ? String(localized: "Only you and your devices", bundle: .module) : sharedWith.map(personName).joined(separator: ", ")
    }

    var placeLabel: String? {
        guard let place else { return nil }
        return switch place.kind {
        case .remote: String(localized: "On \(place.name)", bundle: .module)
        case .container: String(localized: "In the container \(place.name)", bundle: .module)
        case .vm: String(localized: "In the virtual machine \(place.name)", bundle: .module)
        }
    }
}

public extension SessionSign {
    var label: String {
        switch self {
        case .changed: String(localized: "New activity", bundle: .module)
        case .hand: String(localized: "Needs your approval", bundle: .module)
        case .question: String(localized: "Needs your answer", bundle: .module)
        case .key: String(localized: "Needs you to sign in", bundle: .module)
        case .done: String(localized: "Done", bundle: .module)
        case .failed: String(localized: "Failed", bundle: .module)
        }
    }
}

public extension AgentMark {
    init(session: RuntimeSession, size: CGFloat = 22, activity: Activity = .awake) {
        self.init(kind: session.agent, account: session.programAccount, size: size, activity: activity, root: session.runsAsRoot)
    }
}

public extension HelperMarks {
    init(session: RuntimeSession) {
        self.init(kind: session.agent, account: session.programAccount, count: session.workingHelpers)
    }
}
