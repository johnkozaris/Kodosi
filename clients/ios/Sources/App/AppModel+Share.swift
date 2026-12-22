import Foundation
import KodosiBridge
import KodosiDesign
import KodosiTerminalSessions
import UserNotifications

enum ShareTarget {
    case dosi(DosiComputer)
    case session(SessionAudience, name: String)

    var title: String {
        switch self {
        case let .dosi(computer): "Dosi · \(computer.name)"
        case let .session(_, name): name
        }
    }
}

enum ShareAction: Equatable {
    case message(destination: String)
    case dosi(conversation: String?)
    case paste(program: String?)
    case unavailable(String)
}

extension AppModel {
    func resetShares() {
        shareOwner = nil
        sendingShare = nil
        pendingShares = []
        reviewingShares = false
        shareRoute = nil
    }

    func resolveShares(review: Bool = false) {
        guard account.authResolved, !account.signingIn, let shareInbox else { return }
        do {
            let owner = try shareInbox.bind(to: account.isReady ? account.userId : nil, reminders: push.shareReminders)
            if owner?.generation != shareOwner?.generation { resetShares() }
            shareOwner = owner
            guard inFront || owner == nil else { return }
            let items = try owner.map { try shareInbox.items(for: $0) } ?? []
            let incoming = items.contains { item in !item.reviewed && !pendingShares.contains { $0.id == item.id } }
            if pendingShares != items { pendingShares = items }
            if items.isEmpty {
                reviewingShares = false
            } else if review || push.openedShare || incoming && push.opened == nil && !talkWanted && !notes.raised {
                notes.lower()
                reviewingShares = true
            }
            push.openedShare = false
            UNUserNotificationCenter.current().removeDeliveredNotifications(withIdentifiers: [ShareInbox.reminder])
        } catch {
            if shareOwner?.account != account.userId { resetShares() }
            if inFront { notices.show(ShareInbox.Failure.unreadable.localizedDescription) }
        }
    }

    func saveShare(_ item: ShareInbox.Item) throws {
        guard let owner = shareOwner, owner.account == account.userId, owner.generation == item.generation,
              let shareInbox, let index = pendingShares.firstIndex(where: { $0.id == item.id })
        else { throw RuntimeError.accountChanged }
        try shareInbox.publish(item, for: owner)
        pendingShares[index] = item
    }

    func discardShare(_ item: ShareInbox.Item) throws {
        guard let shareInbox, item.generation == shareOwner?.generation else { throw RuntimeError.accountChanged }
        try shareInbox.remove(item)
        pendingShares.removeAll { $0.id == item.id }
        if pendingShares.isEmpty { reviewingShares = false }
    }

    func chooseShareTarget(_ target: ShareTarget) {
        guard inFront, sendingShare == nil else { return }
        switch target {
        case let .session(session, _):
            shareRoute = .session(session.id)
        case let .dosi(computer):
            guard canChooseDosi(computer) else { return }
            dosiDevice = computer.device
            shareRoute = .dosi
        }
    }

    func canChooseDosi(_ computer: DosiComputer) -> Bool {
        !dosi.sending && dosiTalk.phase == .off &&
            (dosiComputer?.device == computer.device || dosi.draft.isEmpty && dosi.attachments.isEmpty)
    }

    private func reviewedSession(_ expected: SessionAudience) -> RuntimeSession? {
        guard let session = sessions.session(expected.id), !session.hidden, !session.isDosi, session.canOpen,
              session.audience == expected else { return nil }
        return session
    }

    func shareAction(for target: ShareTarget, files: Bool) -> ShareAction {
        let connecting = ShareAction.unavailable(String(localized: "Connecting…"))
        let changed = ShareAction.unavailable(String(localized: "This session changed. Choose a destination again.", table: "Share"))
        let waiting = ShareAction.unavailable(String(localized: "Answer the request in the session first.", table: "Share"))
        guard inFront, account.isReady, !account.signingIn else { return connecting }
        switch target {
        case let .dosi(computer):
            guard computer.device == dosiComputer?.device, trustedDosiComputer(computer.device) != nil else { return changed }
            guard dosiConnected, canChooseDosi(computer) else { return connecting }
            if !dosi.openQuestions.isEmpty { return waiting }
            if files, !dosiTakesFiles(on: computer) {
                return dosiAway(computer) ? .unavailable(String(localized: "\(computer.name) is offline")) : connecting
            }
            return .dosi(conversation: dosi.snapshot?.conversation?.id)
        case let .session(chosen, _):
            guard let session = reviewedSession(chosen) else { return changed }
            if session.hostOffline || session.unreachable(online: account.online) { return .unavailable(session.statusLabel(online: account.online)) }
            guard session.canControl, !session.waitsForConnection, session.startingChat != true,
                  sessions.watchingSessionId == session.id else { return connecting }
            if session.programStatus?.kind != nil { return waiting }
            if session.shownFace == .chat {
                let chat = sessions.chats.chat(session.id)
                if let failure = chat.failure { return .unavailable(failure) }
                if chat.question != nil { return waiting }
                guard session.face != nil, let destination = chat.messageDestination else { return connecting }
                return .message(destination: destination)
            }
            guard sessions.live.renderState(for: session.id) == .rendered else { return connecting }
            return .paste(program: session.program)
        }
    }

    func sendShare(_ item: ShareInbox.Item, attachments: DraftAttachments, to target: ShareTarget, action: ShareAction) async throws {
        guard sendingShare == nil, reviewingShares, inFront, !item.damaged, attachments.preparing == 0,
              attachments.pictures.count + attachments.files.count == item.names.count,
              let shareInbox, let owner = shareOwner, try shareInbox.items(for: owner).contains(item),
              shareAction(for: target, files: !item.names.isEmpty) == action
        else { throw RuntimeError.unavailable }
        let epoch = accountEpoch
        sendingShare = item.id
        defer { if accountEpoch == epoch { sendingShare = nil } }
        // A crash after submission must leave the original and a warning, never an automatic retry.
        var marked = item
        marked.attempted = target.title
        try saveShare(marked)
        let text = item.text.trimmingCharacters(in: .whitespacesAndNewlines)
        // Writing pictures to disk can suspend after the user has reviewed who will receive them.
        @MainActor func stillCurrent() -> Bool {
            guard case let .session(expected, _) = target, let session = reviewedSession(expected), session.canControl else { return false }
            switch action {
            case .message: return session.shownFace == .chat
            case let .paste(program): return session.shownFace == .terminal && session.program == program
            default: return false
            }
        }
        do {
            switch (target, action) {
            case let (.session(session, _), .message(destination)):
                try await sessions.chats.chat(session.id).sendShared(text, attachments: attachments, to: destination, stillCurrent: stillCurrent)
            case let (.session(session, _), .paste):
                try await commands.paste(into: session.id, incarnation: session.incarnationId, text: text,
                                         pictures: attachments.pictures.map(\.data), files: attachments.files.map(\.url), stillCurrent: stillCurrent)
            case let (.dosi(computer), .dosi):
                try await dosi.send(text, context: DosiContext(), to: computer,
                                    pictures: attachments.pictures.map(\.data), files: attachments.files.map(\.url))
            default: throw RuntimeError.unavailable
            }
        } catch {
            if accountEpoch == epoch {
                switch error {
                case RuntimeError.refused, RuntimeError.rejected, RuntimeError.unavailable: try saveShare(item)
                default: break
                }
            }
            throw error
        }
        guard accountEpoch == epoch else { return }
        try discardShare(marked)
        reviewingShares = false
        guard inFront else { return }
        if case .paste = action {
            notices.confirm(String(localized: "Pasted without Return", table: "Share"))
        } else {
            notices.confirm(String(localized: "Sent to \(target.title)", table: "Share"))
        }
    }
}
