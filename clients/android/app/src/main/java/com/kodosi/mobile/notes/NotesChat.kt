package com.kodosi.mobile.notes

import android.content.Context
import android.util.Base64
import com.kodosi.mobile.AppModel
import com.kodosi.mobile.SentFiles
import com.kodosi.mobile.chat.dock.ChatAttachments
import com.kodosi.mobile.chat.dock.DraftPicture
import com.kodosi.mobile.runtime.quietly

/** A message that begins in a note, with a picture of the handwriting as a PNG in base64. */
internal class NotesDraft(val text: String, val ink: String?)

/**
 * Shows the chat of a session, or of Dosi without one. A message that begins in a note is in its box then, and nobody
 * gets it before the person sends it there. False when there is no such chat, or no room in it for the picture.
 */
internal suspend fun AppModel.openChat(
    session: String?,
    draft: NotesDraft?,
    context: Context,
    thumbnailSide: Int,
    show: (String?) -> Unit
): Boolean {
    val there = if (draft == null) {
        session == null || sessions.session(session) != null
    } else {
        begin(draft, session, context, thumbnailSide)
    }
    if (there) show(session)
    return there
}

private suspend fun AppModel.begin(draft: NotesDraft, session: String?, context: Context, side: Int): Boolean {
    val person = account.state.value.userId
    val picture = draft.ink?.let { inkPicture(it, context, side) ?: return false }
    // The picture takes a moment, and somebody else can sign in meanwhile.
    val begun = account.state.value.run { isReady && userId == person } && put(draft.text, picture, session)
    if (!begun) picture?.discard()
    return begun
}

private suspend fun inkPicture(ink: String, context: Context, side: Int): DraftPicture? {
    var picture: DraftPicture? = null
    quietly {
        picture = SentFiles.stage(context) { folder ->
            val file = folder.resolve("ink.png")
            file.writeBytes(Base64.decode(ink, Base64.DEFAULT))
            checkNotNull(ChatAttachments.picture(context, file, side))
        }
    }
    return picture
}

private fun AppModel.put(text: String, picture: DraftPicture?, session: String?): Boolean {
    if (session == null) {
        if (!dosi.state.value.status.takesMessages) return false
        if (picture != null && !dosi.draft.attachments.add(picture)) return false
        dosi.ask(text)
        return true
    }
    if (sessions.session(session)?.chats != true) return false
    val chat = chats.chat(session)
    if (picture != null && !chat.attachments.add(picture)) return false
    chat.begin(text)
    return true
}
