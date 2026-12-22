package com.kodosi.mobile.chat

import androidx.compose.foundation.text.input.TextFieldState
import androidx.compose.runtime.Stable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import com.kodosi.mobile.runtime.RuntimeFailure
import com.kodosi.mobile.ui.dropSent
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.CoroutineStart
import kotlinx.coroutines.launch

/** A message while someone writes it: the words, the files, and whether they are on their way. */
@Stable
internal open class MessageDraft(val scope: CoroutineScope) {
    val words = TextFieldState()
    var sending by mutableStateOf(false)
        private set

    /** Why the last try did not go out. */
    var failure by mutableStateOf<String?>(null)
        protected set
    private var going: DraftAttachments? = null
    var attachments by mutableStateOf(newAttachments())
        private set

    /** Whether something is here that can go out. */
    open val ready: Boolean
        get() = !sending && attachments.preparing == 0 && (words.text.isNotBlank() || attachments.items.isNotEmpty())

    protected open val begun: Boolean
        get() = going === attachments || attachments.items.isNotEmpty() || attachments.preparing > 0

    private fun newAttachments() = DraftAttachments({ sending }) { filesChanged() }

    protected open fun filesChanged() {
        failure = null
    }

    /** Starts without files. Those on their way go away once their message is settled. */
    open fun replaceAttachments() {
        val old = attachments
        attachments = newAttachments()
        failure = null
        scope.launch(start = CoroutineStart.UNDISPATCHED) { old.retire(old === going) }
    }

    /** The draft waits while another message goes out in its place. */
    suspend fun hold(work: suspend () -> Unit) {
        sending = true
        try {
            work()
        } finally {
            sending = false
        }
    }

    /**
     * Sends the words and files, and returns whether they went out. Only what went out leaves the draft; what someone
     * typed meanwhile stays. `here` is false once the draft has moved on to another message.
     */
    suspend fun send(
        went: (typed: String, here: Boolean) -> Unit = { typed, here -> if (here) words.dropSent(typed) },
        failed: (RuntimeFailure, here: Boolean) -> Unit = { error, here -> if (here) failure = error.localizedMessage },
        work: suspend (String, List<DraftAttachment>) -> Unit
    ): Boolean {
        val typed = words.text.toString()
        val batch = attachments
        val files = batch.items
        going = batch
        sending = true
        failure = null
        batch.refusal = null
        try {
            work(typed, files)
            went(typed, batch === attachments)
            batch.discard(files)
            return true
        } catch (error: RuntimeFailure) {
            failed(error, batch === attachments)
            return false
        } finally {
            if (batch !== attachments) batch.discard(batch.items)
            going = null
            sending = false
        }
    }
}
