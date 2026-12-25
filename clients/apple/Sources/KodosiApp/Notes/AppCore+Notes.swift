import KodosiBridge
import KodosiDesign

/// Whose chat the notes open.
public enum NotesChat {
    case dosi
    case session(RuntimeSession)
}

public extension AppCore {
    /// Puts the message that begins in a note into the box of the chat, and says which one to show.
    func begin(_ draft: NotesDraft?, in session: String?) -> NotesChat? {
        guard let session else {
            if let picture = draft?.picture, !dosi.attachments.add(picture) { return nil }
            if let draft { dosi.ask(about: draft.text) }
            return .dosi
        }
        guard let session = sessions.session(session) else { return nil }
        if let draft {
            let chat = chats.chat(session.id)
            if let picture = draft.picture, !chat.attachments.add(picture) { return nil }
            chat.write(draft.text)
        }
        return .session(session)
    }
}
