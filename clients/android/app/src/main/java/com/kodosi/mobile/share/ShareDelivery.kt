package com.kodosi.mobile.share

import android.content.Context
import com.kodosi.mobile.AppModel
import com.kodosi.mobile.R
import com.kodosi.mobile.chat.DraftAttachment
import com.kodosi.mobile.chat.DraftFile
import com.kodosi.mobile.chat.DraftPicture
import com.kodosi.mobile.dosi.DosiComputer
import com.kodosi.mobile.dosi.DosiTalk
import com.kodosi.mobile.dosi.computer
import com.kodosi.mobile.runtime.NotSent
import com.kodosi.mobile.runtime.RuntimeFailure
import com.kodosi.mobile.runtime.fields
import com.kodosi.mobile.runtime.string
import com.kodosi.mobile.sessions.RuntimeSession
import com.kodosi.mobile.sessions.SessionFace

internal sealed interface ShareAction {
    data class Dosi(val computer: DosiComputer, val conversation: String?) : ShareAction

    data class Session(val session: RuntimeSession, val chat: String?) : ShareAction
}

internal fun AppModel.canChooseDosi(computer: DosiComputer): Boolean {
    val draft = dosi.draft
    return !draft.sending && dosiTalk.phase == DosiTalk.Phase.OFF &&
        (
            dosi.state.value.computer(account.state.value) == computer ||
                (draft.words.text.isEmpty() && draft.attachments.items.isEmpty() && draft.attachments.preparing == 0)
            )
}

/** A paste would answer what the terminal asks. A message for the chat waits behind the question. */
internal val RuntimeSession.answersFirst: Boolean get() = needsUser && shownFace == SessionFace.TERMINAL

internal fun RuntimeSession.readyForShare() =
    shareable && canControl && !waitsForConnection && !unreachable && !answersFirst

internal suspend fun deliverShare(model: AppModel, context: Context, share: IncomingShare, action: ShareAction) {
    val staged = share.attachments.items
    share.sending = true
    share.failure = null
    val previous = share.unconfirmed
    try {
        val text = share.message()
        if (text.isEmpty() && staged.isEmpty()) return
        val account = model.account.state.value
        if (!account.isReady || account.userId != share.account) {
            throw RuntimeFailure(model.words.accountChanged)
        }
        if (!model.inFront || model.lock.locked.value) throw offline(context)
        val leaves = { share.unconfirmed = true }
        when (action) {
            is ShareAction.Dosi -> model.sendToDosi(context, action, text, staged, leaves)
            is ShareAction.Session -> model.sendToSession(context, action, text, staged, leaves)
        }
        model.shares.dismiss(share)
    } catch (_: IncomingShare.TextTooLong) {
        share.failure = context.getString(R.string.share_text_too_long)
    } catch (failure: RuntimeFailure) {
        if (failure is NotSent) share.unconfirmed = previous
        share.failure = failure.message?.takeIf { it.isNotBlank() } ?: model.words.didNotWork
    } finally {
        share.sending = false
        if (model.shares.current !== share) share.attachments.discard(staged)
    }
}

private fun offline(context: Context) = RuntimeFailure(context.getString(R.string.not_connected))

private suspend fun AppModel.sendToDosi(
    context: Context,
    chosen: ShareAction.Dosi,
    text: String,
    staged: List<DraftAttachment>,
    leaves: () -> Unit
) {
    val account = account.state.value
    val current = dosi.state.value
    if (current.computer(account) != chosen.computer || !canChooseDosi(chosen.computer) ||
        current.snapshot?.conversation?.id != chosen.conversation ||
        current.questions.isNotEmpty() ||
        !dosi.canSubmit(account, staged.isNotEmpty())
    ) {
        throw offline(context)
    }
    leaves()
    dosi.send(text, chosen.computer, staged)
}

/** Only to the session as the person saw it when they chose it. */
private suspend fun AppModel.sendToSession(
    context: Context,
    action: ShareAction.Session,
    text: String,
    staged: List<DraftAttachment>,
    leaves: () -> Unit
) {
    val chosen = action.session
    val session = sessions.session(chosen.id)
    if (!account.state.value.online) throw offline(context)
    if (session == null || !session.readyForShare() || sessions.watching != chosen.id ||
        session.incarnationId != chosen.incarnationId || session.program != chosen.program ||
        session.shownFace != chosen.shownFace || session.hostDeviceId != chosen.hostDeviceId ||
        session.ownerUserId != chosen.ownerUserId
    ) {
        throw RuntimeFailure(context.getString(R.string.share_session_unavailable))
    }
    val pictures = staged.filterIsInstance<DraftPicture>().map { it.file }
    val files = staged.filterIsInstance<DraftFile>().map { it.file }
    if (session.shownFace == SessionFace.CHAT) {
        if (session.face == null || action.chat == null) throw offline(context)
        leaves()
        chats.chat(session.id).sendShared(action.chat, text, pictures, files)
    } else {
        val terminal = visits.visible
        if (terminal?.sessionId != session.id || !terminal.canPaste) throw offline(context)
        leaves()
        sessions.act(
            "session.paste",
            session,
            fields(
                "pictures" to pictures.map { it.absolutePath },
                "files" to files.map { it.absolutePath },
                "text" to text
            )
        )
    }
}
