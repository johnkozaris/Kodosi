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

    /// The agent's words in the first line, when the person asked for that and they are worth it.
    func leadingSummary(_ summaryFirst: Bool) -> String? {
        summaryFirst ? summary : nil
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
}

public extension SessionSign {
    /// What the mark says to someone who cannot see it. The mark stands in many places beside the session list.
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
