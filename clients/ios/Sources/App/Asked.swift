import KodosiBridge

/// What the person asked for outside the pages of the app, until the app did it. The last one counts.
enum Asked: Equatable {
    /// The session of a notification.
    case session(String)
    case invite(String)
    /// The code of an account's device that this one joins.
    case join(String)
    case talk
    /// The shares that a reminder is about.
    case shares
    /// Where a share or a note is to go.
    case place(Place)

    enum Place: Equatable {
        case dosi, session(String)
    }

    /// It is for the person who signs in next.
    var outlivesAccount: Bool {
        switch self {
        case .invite, .join: true
        case .session, .talk, .shares, .place: false
        }
    }
}

extension AppModel {
    var talkGranted: Bool {
        asked == .talk && !shares.reviewing && shares.sending == nil && inFront && dosiTalk.available && dosiTalkComputer != nil
    }

    func wantTalk() {
        guard !shares.reviewing, shares.sending == nil else { return }
        asked = .talk
    }

    func talkAsWanted() {
        guard talkGranted else { return }
        asked = nil
        talkWithDosi()
    }

    func endDosiTalk() {
        if asked == .talk { asked = nil }
        dosiTalk.end()
    }

    /// The code waits until the sign-in asks for one.
    func joinAsAsked() {
        guard case let .join(code) = asked, account.joinDevice(scanned: code) || account.isReady else { return }
        asked = nil
    }
}
