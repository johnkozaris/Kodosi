import KodosiBridge
import KodosiDesign

public extension AppCore {
    /// Shows the chat of a session, or of Dosi without one, and begins the message of a note in its box. Nothing
    /// moves when there is no such chat, or when it cannot take the message.
    func openChat(of id: String?, draft: NotesDraft?, show: (RuntimeSession?) -> Bool) -> Bool {
        guard let id else {
            return begin(draft, in: dosi.attachments, takes: dosi.status.takesMessages, show: { show(nil) }, write: { dosi.ask(about: $0) })
        }
        guard let session = sessions.session(id) else { return false }
        let chat = chats.chat(id)
        return begin(draft, in: chat.attachments, takes: session.chats, show: { show(session) }, write: { chat.begin($0) })
    }

    /// The words go in last, or a second try would bring them twice.
    private func begin(_ draft: NotesDraft?, in box: DraftAttachments, takes: Bool, show: () -> Bool, write: (String) -> Void) -> Bool {
        guard let draft else { return show() }
        guard takes, draft.picture.map(box.takes) ?? true, show() else { return false }
        if let picture = draft.picture { _ = box.add(picture) }
        write(draft.text)
        return true
    }
}
