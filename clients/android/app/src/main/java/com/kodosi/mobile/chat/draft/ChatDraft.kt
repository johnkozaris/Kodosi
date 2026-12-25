package com.kodosi.mobile.chat.draft

import androidx.compose.runtime.Stable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import com.kodosi.mobile.chat.ChatSnapshot
import com.kodosi.mobile.chat.ChatTarget
import com.kodosi.mobile.chat.StoredDraft
import com.kodosi.mobile.chat.dock.DraftAttachment
import com.kodosi.mobile.runtime.CommandSink
import com.kodosi.mobile.runtime.fields
import kotlinx.coroutines.CoroutineScope
import kotlinx.serialization.Serializable

/** The message of one chat. It follows its conversation, and names the files that did not survive the end of the app. */
@Stable
internal class ChatDraft(
    private val commands: CommandSink,
    private val session: String,
    chat: CoroutineScope,
    scope: CoroutineScope,
    private val destination: () -> String?
) : MessageDraft(scope, UnsentWords(commands, chat)) {
    @Serializable
    internal data class Saved(
        val session: String,
        val destination: String,
        val draftKey: String?,
        val files: List<String>
    )

    private var pendingRestore: Saved? = null
    private var restored = false

    /** The conversation that the message belongs to, once the provider named it. */
    var key: String? = null
        private set

    /** What this phone kept for the conversation that the next frame names. */
    var stored: StoredDraft? = null
    private var expectedFiles by mutableStateOf(emptyList<String>())

    val literal: Boolean get() = unsent.literal

    /** The person began a message that is not in the box yet: they speak it, or a keyboard on the screen is up for it. */
    var writing by mutableStateOf(false)

    val empty: Boolean
        get() = words.text.isBlank() && attachments.items.isEmpty() && attachments.preparing == 0

    val missingFiles: List<String>
        get() {
            if (expectedFiles.isEmpty()) return emptyList()
            val missing = expectedFiles.toMutableList()
            for (item in attachments.items) missing.remove(item.name)
            return missing
        }

    override val ready: Boolean get() = super.ready && missingFiles.isEmpty()

    fun removeMissingFiles() {
        expectedFiles = emptyList()
    }

    override fun filesChanged() {
        super.filesChanged()
        pendingRestore = null
        if (missingFiles.isEmpty()) expectedFiles = emptyList()
    }

    override fun replaceAttachments() {
        super.replaceAttachments()
        expectedFiles = emptyList()
    }

    /** The files go with the app. Their names stay with the screen. */
    fun saved(): Saved? {
        pendingRestore?.let { return it }
        val destination = destination() ?: return null
        val files = attachments.items.map { it.name } + missingFiles
        return if (files.isEmpty()) null else Saved(session, destination, key, files)
    }

    fun restore(saved: Saved?, chat: ChatSnapshot?) {
        if (restored) return
        restored = true
        if (saved == null || saved.session != session) return
        pendingRestore = saved
        chat?.let(::resume)
    }

    fun resume(chat: ChatSnapshot) {
        val saved = pendingRestore ?: return
        // A provider can publish the conversation key after the first snapshot.
        if (saved.draftKey != null && chat.facts.draftKey == null) return
        val same = saved.draftKey?.let { it == chat.facts.draftKey } ?: (saved.destination == chat.destination)
        pendingRestore = null
        if (same) expectedFiles = saved.files
    }

    fun holds(target: ChatTarget): Boolean =
        if (target.draftKey != null) target.draftKey == key else target.destination == destination()

    fun append(added: String) {
        if (added.isNotEmpty()) unsent.append(added)
    }

    fun line(added: String) = unsent.line(added)

    /** Adds words to an earlier conversation of this session. */
    fun append(added: String, conversation: String) {
        commands.send("draft.append", fields("place" to DraftPlace.chat(session, conversation), "text" to added))
    }

    fun close() {
        pendingRestore = null
        unsent.close()
        replaceAttachments()
    }

    fun follow(next: String?) {
        if (next == key) return
        if (key != null) replaceAttachments()
        key = next
        val kept = stored?.takeIf { it.key == next }?.draft
        stored = null
        unsent.move(next?.let { DraftPlace.chat(session, it) }, kept ?: MessageWords())
    }

    suspend fun send(target: ChatTarget, work: suspend (MessageWords, List<DraftAttachment>) -> Unit): Boolean {
        pendingRestore = null
        return send(here = { holds(target) || (target.draftKey == null && key == null) }, work = work)
    }
}
