package com.kodosi.mobile.chat.draft

import android.content.Context
import android.net.Uri
import androidx.compose.foundation.text.input.TextFieldState
import androidx.compose.runtime.Stable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import com.kodosi.mobile.BuildConfig.KODOSI_MESSAGE_MAX_BYTES
import com.kodosi.mobile.BuildConfig.KODOSI_MESSAGE_MAX_FILES
import com.kodosi.mobile.R
import com.kodosi.mobile.chat.dock.ChatAttachments
import com.kodosi.mobile.chat.dock.DraftAttachment
import com.kodosi.mobile.chat.dock.DraftPicture
import com.kodosi.mobile.runtime.RuntimeFailure
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.CoroutineStart
import kotlinx.coroutines.NonCancellable
import kotlinx.coroutines.currentCoroutineContext
import kotlinx.coroutines.ensureActive
import kotlinx.coroutines.launch
import kotlinx.coroutines.sync.Mutex
import kotlinx.coroutines.sync.withLock
import kotlinx.coroutines.withContext

/** A message while someone writes it: the words, the files, and whether they are on their way. */
@Stable
internal open class MessageDraft(val scope: CoroutineScope, val unsent: UnsentWords) {
    val words: TextFieldState get() = unsent.box
    var sending by mutableStateOf(false)
        private set

    /** Why the last try did not go out. */
    var failure by mutableStateOf<String?>(null)
        private set
    private var going: DraftAttachments? = null
    var attachments by mutableStateOf(newAttachments())
        private set

    /** Whether something is here that can go out. */
    open val ready: Boolean
        get() = !sending && attachments.preparing == 0 && (words.text.isNotBlank() || attachments.items.isNotEmpty())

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
     * typed meanwhile stays. [here] is false once the box shows another message.
     */
    suspend fun send(
        here: () -> Boolean = { true },
        work: suspend (MessageWords, List<DraftAttachment>) -> Unit
    ): Boolean {
        val message = unsent.now()
        val batch = attachments
        val files = batch.items
        going = batch
        sending = true
        failure = null
        batch.refusal = null
        try {
            work(message, files)
            if (here()) unsent.sent(message)
            batch.discard(files)
            return true
        } catch (error: RuntimeFailure) {
            if (here()) failure = error.localizedMessage
            return false
        } finally {
            if (batch !== attachments) batch.discard(batch.items)
            going = null
            sending = false
        }
    }
}

internal class DraftAttachments(private val sending: () -> Boolean, private val changed: () -> Unit = {}) {
    var items by mutableStateOf(emptyList<DraftAttachment>())
        private set
    var preparing by mutableIntStateOf(0)
        private set
    var refusal by mutableStateOf<String?>(null)

    private val readying = Mutex()
    private var retired = false

    suspend fun retire(inFlight: Boolean) {
        retired = true
        if (!inFlight) discard(items)
    }

    suspend fun add(context: Context, uris: List<Uri>, side: Int, accepted: () -> Unit = {}) {
        if (retired || sending()) return
        val most = KODOSI_MESSAGE_MAX_FILES
        val limit = context.resources.getQuantityString(
            R.plurals.chat_files_too_many,
            most,
            most,
            KODOSI_MESSAGE_MAX_BYTES shr 20
        )
        if (uris.size > most - items.size - preparing) {
            refusal = limit
            return
        }
        refusal = null
        preparing += uris.size
        val added = mutableListOf<DraftAttachment>()
        try {
            readying.withLock {
                for (uri in uris) {
                    if (retired) return
                    val held = items + added
                    val next = ChatAttachments.ready(context, uri, side, limit)
                    added += next
                    currentCoroutineContext().ensureActive()
                    if (!ChatAttachments.fits(held, next)) throw RuntimeFailure(limit)
                }
                if (retired) return
                accepted()
                items = items + added
                added.clear()
                changed()
            }
        } catch (failure: RuntimeFailure) {
            refusal = failure.message
        } finally {
            preparing -= uris.size
            withContext(NonCancellable) { added.forEach { it.discard() } }
        }
    }

    suspend fun remove(item: DraftAttachment) {
        if (sending() || item !in items) return
        refusal = null
        discard(listOf(item))
    }

    suspend fun discard(sent: List<DraftAttachment>) {
        items = items - sent.toSet()
        if (!retired) changed()
        withContext(NonCancellable) { sent.forEach { it.discard() } }
    }

    fun add(picture: DraftPicture): Boolean {
        if (retired || sending() || preparing > 0 || !ChatAttachments.fits(items, picture)) return false
        refusal = null
        items = items + picture
        changed()
        return true
    }
}
