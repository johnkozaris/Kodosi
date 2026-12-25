import AppKit
import KodosiBridge
import KodosiDesign
import KodosiTerminalSessions

/// What the person chose outside the window, until it can open.
enum Asked: Equatable {
    case link(String)
    case notification(String, until: ContinuousClock.Instant)
}

extension AppDependencies {
    /// Opens what was asked once its session is known. A link also asks for one that is in no list.
    func openAsked() {
        switch asked {
        case let .link(id) where session(id) != nil || (account.userId != nil && !account.state.isUnderWay):
            asked = nil
            opener.open(id)
        case let .notification(_, until) where until < .now:
            asked = nil
        case let .notification(id, _):
            guard let target = sessions.entries.notificationTarget(id) else { return }
            asked = nil
            opener.open(target.id)
            if canvasOpen(target.id) {
                canvas.use(target)
            }
        case .link, nil:
            break
        }
    }

    /// Takes the events that only the app of a computer gets.
    func receiveOwn(_ event: RuntimeEvent) throws -> Bool {
        switch event.type {
        case "session.show":
            guard let id = event.string("sessionId") else { return true }
            showAsked()
            workbench.section = .sessions
            opener.open(id, picked: false)
        case "project.show":
            guard let id = event.string("projectId") else { return true }
            showAsked()
            openProject(id: id)
        case "session.notice":
            event.string("message").map(show)
        case "term.bell":
            if let id = event.string("sessionId"), sessions.live[id] != nil { NSSound.beep() }
        case "term.attention", "term.notification":
            sessionNotifications.receive(event)
        case "system.restart":
            restartStops = try event.value("stops")
            updater.quiet = try event.value("quiet")
        case let type where type.hasPrefix("meeting."):
            try receiveMeeting(event)
        default:
            return false
        }
        return true
    }

    private func showAsked() {
        if inFront {
            windows.showMain()
        } else {
            windows.askAttention()
        }
    }
}
