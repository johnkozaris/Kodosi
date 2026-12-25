package com.kodosi.mobile.sessions

import androidx.compose.runtime.Composable
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.res.stringResource
import com.kodosi.mobile.AppModel
import com.kodosi.mobile.R
import com.kodosi.mobile.runtime.fields
import com.kodosi.mobile.ui.ConfirmDialog
import com.kodosi.mobile.ui.TextEntryDialog

/** What the page asks the person, one thing at a time. */
internal enum class SessionPrompt { RENAME, SHARE, CLOSE, LEAVE }

/** The questions of the page: the clipboard for a program, a new name, the end of the session, who may use it. */
@Composable
internal fun SessionPrompts(
    model: AppModel,
    session: RuntimeSession,
    prompt: SessionPrompt?,
    desk: TerminalDesk,
    dismiss: () -> Unit,
    closing: (chat: Boolean) -> Unit,
    back: () -> Unit,
    addFriend: () -> Unit
) {
    val context = LocalContext.current
    desk.clipboardAnswer?.let { answer ->
        fun reply(text: String) {
            if (!answer(text) && text.isNotEmpty()) model.notify(model.words.didNotWork)
        }
        ConfirmDialog(
            stringResource(R.string.clipboard_title),
            stringResource(R.string.clipboard_request, session.name),
            stringResource(R.string.allow),
            { desk.clipboardAnswer = null },
            decline = { reply("") }
        ) {
            val clipboard = context.getSystemService(android.content.ClipboardManager::class.java)
            reply(clipboard.primaryClip?.takeIf { it.itemCount > 0 }?.getItemAt(0)?.text?.toString().orEmpty())
        }
    }
    when (prompt) {
        SessionPrompt.RENAME -> if (session.isOwner) {
            TextEntryDialog(
                stringResource(R.string.rename),
                stringResource(R.string.name),
                session.name,
                close = dismiss
            ) { model.sessions.act("session.rename", session, fields("name" to it.trim())) }
        }

        SessionPrompt.CLOSE -> ConfirmDialog(
            stringResource(R.string.close_title, session.name),
            stringResource(R.string.close_session_message),
            stringResource(R.string.close_session),
            dismiss,
            destructive = true
        ) {
            closing(session.shownFace == SessionFace.CHAT)
            model.act {
                try {
                    model.sessions.act("session.close", session)
                } catch (error: Exception) {
                    closing(false)
                    throw error
                }
                back()
            }
        }

        SessionPrompt.LEAVE -> ConfirmDialog(
            stringResource(R.string.leave_title, session.name),
            stringResource(R.string.leave_session_message),
            stringResource(R.string.leave_session),
            dismiss,
            destructive = true
        ) {
            model.act {
                model.sessions.act("session.leave", session)
                back()
            }
        }

        SessionPrompt.SHARE -> SharingSheet(model, session, dismiss = dismiss, addFriend = {
            dismiss()
            addFriend()
        })

        null -> {}
    }
}
